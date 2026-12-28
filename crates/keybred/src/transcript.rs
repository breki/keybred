//! Incremental reads of the local log for one agent conversation.

mod activity;
mod markdown;
#[cfg(test)]
mod tests;

use std::fs::{File, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;

#[cfg(test)]
pub(crate) use activity::ShellResult;
use activity::TerminalCalls;
pub(crate) use activity::{
    Batch, BatchCall, BatchResult, ClaudeCall, TerminalFollowup, ToolEvent,
    ToolKind, ToolResult,
};

use crate::agent_session::{AgentSession, CodexReference};
use crate::session::TabProgram;
use crate::session_catalog::transcript_path;

const MAX_RECORD: u64 = 8 * 1024 * 1024;
const MAX_IMAGE: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_TRANSCRIPT_IMAGE_PIXELS: u64 = 24_000_000;
pub(crate) const MAX_TRANSCRIPT_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_RECORDS_PER_POLL: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    User,
    Assistant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BlockKind {
    #[default]
    Paragraph,
    Heading,
    Quote,
    Code,
    Image,
    VoiceTranscript,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Markdown styles combine independently.
pub(crate) struct Inline {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) strike: bool,
    pub(crate) code: bool,
    pub(crate) link: bool,
}

#[derive(Default)]
pub(crate) struct Block {
    pub(crate) kind: BlockKind,
    pub(crate) text: String,
    pub(crate) highlights: Vec<(Range<usize>, Inline)>,
    pub(crate) links: Vec<(Range<usize>, String)>,
    pub(crate) image: Option<LoadedImage>,
    pub(crate) activity: Option<Box<ToolEvent>>,
    image_target: Option<String>,
}

pub(crate) struct LoadedImage {
    pub(crate) asset: Arc<gpui::Image>,
    pub(crate) pixels: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Block {
    fn activity(event: ToolEvent) -> Self {
        Self {
            activity: Some(Box::new(event)),
            ..Self::default()
        }
    }

    fn image(label: String, target: String) -> Self {
        Self {
            kind: BlockKind::Image,
            text: if label.is_empty() {
                "Image".into()
            } else {
                label
            },
            image_target: Some(target),
            ..Self::default()
        }
    }
}

pub(crate) struct Message {
    pub(crate) role: Role,
    pub(crate) key: Option<String>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) timestamp: Option<jiff::Timestamp>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Status {
    #[default]
    WaitingForSession,
    WaitingForLog,
    UnreadableLog,
    Following,
}

#[derive(Default)]
pub(crate) struct Update {
    pub(crate) reset: bool,
    pub(crate) messages: Vec<Message>,
    pub(crate) status: Status,
    pub(crate) more: bool,
}

#[derive(Default)]
pub(crate) struct TranscriptReader {
    agent: Option<AgentSession>,
    path: Option<PathBuf>,
    reader: LogReader,
    last_lookup: Option<Instant>,
}

impl TranscriptReader {
    pub(crate) fn poll(
        &mut self,
        mut agent: Option<AgentSession>,
        hint: Option<(CodexReference, bool)>,
        directory: &Path,
        now: Instant,
    ) -> Update {
        if let (Some(agent), Some((reference, worked))) = (&mut agent, hint) {
            let known =
                self.agent.and_then(|previous| previous.id).or(agent.id);
            agent.id = reference.resolve(known, worked);
        }
        let changed = self.agent != agent;
        if changed {
            *self = Self {
                agent,
                ..Self::default()
            };
        }
        let Some(agent) = agent.filter(|agent| agent.id.is_some()) else {
            return Update {
                reset: changed,
                ..Update::default()
            };
        };
        if self.path.is_none()
            && self.last_lookup.is_none_or(|last| {
                now.saturating_duration_since(last) >= Duration::from_secs(2)
            })
        {
            self.path = transcript_path(agent);
            self.last_lookup = Some(now);
        }
        if let Some(path) = &self.path {
            match self.reader.read(path, agent.program) {
                Ok(mut update) => {
                    // Bound each update independently. The panel retains the
                    // newest images within the same limits across updates.
                    let mut image_budget = ImageBudget {
                        pixels: MAX_TRANSCRIPT_IMAGE_PIXELS,
                        bytes: MAX_TRANSCRIPT_IMAGE_BYTES,
                    };
                    for block in update
                        .messages
                        .iter_mut()
                        .rev()
                        .flat_map(|message| message.blocks.iter_mut().rev())
                    {
                        image_budget.prepare(block, directory);
                        if let Some(ToolEvent::Result { result, .. }) =
                            block.activity.as_deref_mut()
                        {
                            for image in result.images.iter_mut().rev() {
                                image_budget.prepare(image, directory);
                            }
                        }
                    }
                    update.reset |= changed;
                    return update;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.path = None;
                    self.reader = LogReader::default();
                    return Update {
                        reset: true,
                        status: Status::WaitingForLog,
                        ..Update::default()
                    };
                }
                Err(_) => {
                    return Update {
                        reset: changed,
                        status: Status::UnreadableLog,
                        ..Update::default()
                    };
                }
            }
        }
        Update {
            reset: changed,
            status: Status::WaitingForLog,
            ..Update::default()
        }
    }
}

struct ImageBudget {
    pixels: u64,
    bytes: u64,
}

impl ImageBudget {
    fn prepare(&mut self, block: &mut Block, directory: &Path) {
        let Some(target) = block.image_target.take() else {
            return;
        };
        if let Some(image) =
            load_image(&target, directory, self.pixels, self.bytes)
        {
            self.pixels -= image.pixels;
            self.bytes -= image.asset.bytes().len() as u64;
            block.image = Some(image);
        }
    }
}

#[derive(Clone, Default)]
struct LogReader {
    offset: u64,
    skipping: bool,
    previous_codex_message: Option<MessageStamp>,
    codex_user_images: Option<Arc<[String]>>,
    terminal_calls: Arc<TerminalCalls>,
    identity: Option<LogIdentity>,
    checkpoint: Checkpoint,
}

#[derive(Clone, Copy)]
struct MessageStamp {
    formats: u8,
    digest: u64,
    key: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LogIdentity {
    #[cfg(unix)]
    device_inode: (u64, u64),
    #[cfg(not(unix))]
    created: Option<std::time::SystemTime>,
}

impl LogIdentity {
    fn new(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            #[cfg(unix)]
            device_inode: (metadata.dev(), metadata.ino()),
            #[cfg(not(unix))]
            created: metadata.created().ok(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Checkpoint {
    first: [u8; 32],
    last: [u8; 32],
}

impl Checkpoint {
    pub(crate) fn read(file: &mut File, offset: u64) -> io::Result<Self> {
        let mut sample = Self::default();
        let count = usize::try_from(offset.min(32)).unwrap_or_default();
        if count > 0 {
            file.seek(SeekFrom::Start(0))?;
            file.read_exact(&mut sample.first[..count])?;
            if offset > 32 {
                file.seek(SeekFrom::Start(offset - 32))?;
                file.read_exact(&mut sample.last)?;
            }
        }
        Ok(sample)
    }
}

impl LogReader {
    fn read(&mut self, path: &Path, program: TabProgram) -> io::Result<Update> {
        let mut file = open_log(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "transcript is not a regular file",
            ));
        }
        let length = metadata.len();
        let identity = LogIdentity::new(&metadata);
        let reset = length < self.offset
            || self.identity.is_some_and(|previous| previous != identity)
            || Checkpoint::read(&mut file, self.offset)? != self.checkpoint;
        let mut next = if reset { Self::default() } else { self.clone() };
        next.identity = Some(identity);
        let mut reader = BufReader::new(file);
        reader.seek(SeekFrom::Start(next.offset))?;
        let mut messages = Vec::new();
        let mut line = Vec::new();
        let mut bytes_read = 0;
        let mut caught_up = false;
        for _ in 0..MAX_RECORDS_PER_POLL {
            line.clear();
            let size = reader
                .by_ref()
                .take(MAX_RECORD + 1)
                .read_until(b'\n', &mut line)? as u64;
            let complete = line.ends_with(b"\n");
            if size == 0 || !complete && size <= MAX_RECORD && !next.skipping {
                caught_up = true;
                break;
            }
            next.offset += size;
            bytes_read += size;
            if !next.skipping
                && size <= MAX_RECORD
                && let Ok(record) = serde_json::from_slice(&line)
            {
                messages.extend(next.read_message(program, &record));
            } else {
                next.codex_user_images = None;
            }
            next.skipping = !complete;
            if bytes_read >= MAX_RECORD {
                break;
            }
        }
        if next.offset != self.offset || reset {
            next.checkpoint = Checkpoint::read(reader.get_mut(), next.offset)?;
        }
        *self = next;
        Ok(Update {
            reset,
            messages,
            status: Status::Following,
            more: !caught_up && self.offset < length,
        })
    }

    fn read_message(
        &mut self,
        program: TabProgram,
        record: &Value,
    ) -> Option<Message> {
        if program != TabProgram::Codex {
            return message(program, record);
        }
        let payload = &record["payload"];
        let previous_images = self.codex_user_images.take();
        if record["type"] == "response_item"
            && payload["type"] == "message"
            && payload["role"] == "user"
        {
            // The raw prompt contains wrappers plus the image bytes. Use the
            // next user message for the visible text and attachment order.
            if let Some(content) = payload["content"].as_array() {
                let images: Vec<_> = content
                    .iter()
                    .filter_map(image_block)
                    .filter_map(|block| block.image_target)
                    .collect();
                self.codex_user_images =
                    (!images.is_empty()).then(|| Arc::from(images));
            }
            return None;
        }
        let shell_result = payload["call_id"]
            .as_str()
            .is_some_and(|id| self.terminal_calls.expects_shell_result(id));
        let mut message = message_with_context(program, record, shell_result)?;
        if message.blocks.iter().all(|block| block.activity.is_none())
            && self.duplicate_message(record, &message)
        {
            return None;
        }
        if message.role == Role::User
            && let Some(images) = previous_images
        {
            let count = message
                .blocks
                .iter()
                .filter(|block| block.image_target.is_some())
                .count();
            if count == images.len() {
                let targets = message
                    .blocks
                    .iter_mut()
                    .filter_map(|block| block.image_target.as_mut());
                for (target, embedded) in targets.zip(images.iter()) {
                    if embedded.starts_with("data:")
                        && !target.starts_with("data:")
                    {
                        target.clone_from(embedded);
                    }
                }
            }
        }
        message.blocks.retain_mut(|block| {
            block.activity.as_deref_mut().is_none_or(|event| {
                Arc::make_mut(&mut self.terminal_calls).retain(event, payload)
            })
        });
        if message.blocks.is_empty() {
            return None;
        }
        Some(message)
    }

    fn duplicate_message(&mut self, record: &Value, message: &Message) -> bool {
        let variant =
            match (record["type"].as_str(), record["payload"]["type"].as_str())
            {
                (Some("response_item"), _) => 1,
                (_, Some("item_completed")) => 2,
                _ => 4,
            };
        let mut fingerprint = DefaultHasher::new();
        (message.role == Role::User).hash(&mut fingerprint);
        for block in &message.blocks {
            block.text.hash(&mut fingerprint);
            block.image_target.hash(&mut fingerprint);
        }
        let digest = fingerprint.finish();
        let key = message.key.as_ref().map(|key| {
            let mut fingerprint = DefaultHasher::new();
            key.hash(&mut fingerprint);
            fingerprint.finish()
        });
        if let Some(previous) = self.previous_codex_message
            && previous.digest == digest
            && previous.formats & variant == 0
            && (previous.key.is_none() || key.is_none() || previous.key == key)
        {
            self.previous_codex_message = Some(MessageStamp {
                formats: previous.formats | variant,
                digest,
                key: key.or(previous.key),
            });
            return true;
        }
        self.previous_codex_message = Some(MessageStamp {
            formats: variant,
            digest,
            key,
        });
        false
    }
}

#[cfg(unix)]
pub(crate) fn open_log(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    Ok(File::from(open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )?))
}

#[cfg(not(unix))]
pub(crate) fn open_log(path: &Path) -> io::Result<File> {
    if std::fs::symlink_metadata(path)?.is_file() {
        File::open(path)
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "transcript is not a regular file",
        ))
    }
}

fn codex_special_message(
    kind: &str,
    record: &Value,
    shell_result: bool,
) -> Option<Message> {
    let payload = &record["payload"];
    let item = &payload["item"];
    if kind == "response_item"
        && let Some(event) = ToolEvent::codex(payload, shell_result)
    {
        return Some(Message {
            role: Role::Assistant,
            key: None,
            blocks: vec![Block::activity(event)],
            timestamp: None,
        });
    }
    if kind == "event_msg" {
        match (payload["type"].as_str(), item["type"].as_str()) {
            (Some("image_generation_end"), _) => {
                return generated_image(payload);
            }
            (Some("item_completed"), Some("Extension"))
                if item["kind"] == "image_gen.generation" =>
            {
                return generated_image(item);
            }
            (
                Some("item_completed"),
                Some(
                    "ImageGeneration" | "imageGeneration" | "image_generation",
                ),
            ) => {
                return generated_image(item);
            }
            _ => {}
        }
    }
    None
}

fn message(program: TabProgram, record: &Value) -> Option<Message> {
    message_with_context(program, record, false)
}

fn message_with_context(
    program: TabProgram,
    record: &Value,
    shell_result: bool,
) -> Option<Message> {
    let mut message = decode_message(program, record, shell_result)?;
    message.timestamp = [
        &record["timestamp"],
        &record["payload"]["timestamp"],
        &record["message"]["timestamp"],
        &record["payload"]["item"]["timestamp"],
    ]
    .into_iter()
    .find_map(|value| value.as_str()?.parse().ok());
    Some(message)
}

fn decode_message(
    program: TabProgram,
    record: &Value,
    shell_result: bool,
) -> Option<Message> {
    let kind = record["type"].as_str()?;
    let payload = &record["payload"];
    let item = &payload["item"];
    if program == TabProgram::Codex
        && let Some(message) = codex_special_message(kind, record, shell_result)
    {
        return Some(message);
    }
    let (role, content) = match program {
        TabProgram::Claude
            if record["isSidechain"] != true && record["isMeta"] != true =>
        {
            let role = match kind {
                "user" => Role::User,
                "assistant" => Role::Assistant,
                _ => return None,
            };
            (role, &record["message"]["content"])
        }
        TabProgram::Codex
            if kind == "response_item"
                && payload["type"] == "message"
                && payload["role"] == "assistant" =>
        {
            (Role::Assistant, &payload["content"])
        }
        TabProgram::Codex
            if kind == "event_msg"
                && payload["type"] == "item_completed"
                && item["type"] == "UserMessage" =>
        {
            (Role::User, &item["content"])
        }
        TabProgram::Codex
            if kind == "event_msg"
                && payload["type"] == "item_completed"
                && item["type"] == "AgentMessage" =>
        {
            (Role::Assistant, &item["content"])
        }
        TabProgram::Codex
            if kind == "event_msg" && payload["type"] == "agent_message" =>
        {
            (Role::Assistant, &payload["message"])
        }
        TabProgram::Codex
            if kind == "event_msg" && payload["type"] == "user_message" =>
        {
            (Role::User, &payload["message"])
        }
        _ => return None,
    };
    let user = (role == Role::User).then_some(program);
    let mut blocks = match content {
        Value::String(text) => text_blocks(text, user),
        Value::Array(items) => structured_content(program, items, record, user),
        _ => Vec::new(),
    };
    if kind == "event_msg" && payload["type"] == "user_message" {
        for field in ["images", "local_images"] {
            blocks.extend(
                payload[field]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|target| {
                        Block::image(String::new(), target.to_owned())
                    }),
            );
        }
    }
    let key = match program {
        TabProgram::Claude => record["message"]["id"].as_str(),
        TabProgram::Codex if kind == "response_item" => payload["id"].as_str(),
        TabProgram::Codex => item["id"].as_str(),
        TabProgram::Shell => None,
    }
    .map(str::to_owned);
    (!blocks.is_empty()).then_some(Message {
        role,
        key,
        blocks,
        timestamp: None,
    })
}

fn structured_content(
    program: TabProgram,
    items: &[Value],
    record: &Value,
    user: Option<TabProgram>,
) -> Vec<Block> {
    // Claude records this metadata at the message level, without a tool ID.
    let metadata = if program == TabProgram::Claude
        && items
            .iter()
            .filter(|item| item["type"] == "tool_result")
            .count()
            == 1
    {
        &record["toolUseResult"]
    } else {
        &Value::Null
    };
    items
        .iter()
        .flat_map(|item| {
            if program == TabProgram::Claude
                && let Some(event) = ToolEvent::claude(item, metadata)
            {
                return vec![Block::activity(event)];
            }
            content_blocks(item, user)
        })
        .collect()
}

fn generated_image(item: &Value) -> Option<Message> {
    if item["status"] != "completed" {
        return None;
    }
    let target = item["image"]["result"]
        .as_str()
        .or_else(|| item["result"].as_str())
        .filter(|result| !result.is_empty())
        .map(|result| {
            if result.starts_with("data:") {
                result.to_owned()
            } else {
                format!("data:image/png;base64,{result}")
            }
        })
        .or_else(|| {
            item["saved_path"]
                .as_str()
                .or_else(|| item["savedPath"].as_str())
                .map(str::to_owned)
        })?;
    Some(Message {
        role: Role::Assistant,
        key: item["id"]
            .as_str()
            .or_else(|| item["call_id"].as_str())
            .map(str::to_owned),
        blocks: vec![Block::image("Generated image".into(), target)],
        timestamp: None,
    })
}

fn content_blocks(item: &Value, user: Option<TabProgram>) -> Vec<Block> {
    match item["type"].as_str() {
        Some("Text" | "text" | "input_text" | "output_text") => item["text"]
            .as_str()
            .map_or_else(Vec::new, |text| text_blocks(text, user)),
        _ => image_block(item).into_iter().collect(),
    }
}

fn text_blocks(text: &str, user: Option<TabProgram>) -> Vec<Block> {
    if user == Some(TabProgram::Claude)
        && let Some(text) = claude_command(text)
    {
        return vec![Block {
            text,
            ..Block::default()
        }];
    }
    if user == Some(TabProgram::Codex)
        && let Some((input, transcript)) = realtime_delegation(text)
    {
        let mut blocks = markdown::parse(input);
        if let Some(transcript) =
            transcript.filter(|text| !text.trim().is_empty())
        {
            blocks.push(voice_transcript(transcript));
        }
        return blocks;
    }
    markdown::parse(text)
}

fn realtime_delegation(text: &str) -> Option<(&str, Option<&str>)> {
    // Codex includes the recent conversation as context for the new prompt.
    let body = text
        .trim()
        .strip_prefix("<realtime_delegation>")?
        .strip_suffix("</realtime_delegation>")?
        .trim();
    let body = body
        .strip_prefix("<source>transcript_tail_flush</source>")
        .unwrap_or(body)
        .trim_start();
    let (input, rest) = body.strip_prefix("<input>")?.split_once("</input>")?;
    let rest = rest.trim();
    if rest.is_empty() {
        return Some((input, None));
    }
    let transcript = rest
        .strip_prefix("<transcript_delta>")?
        .strip_suffix("</transcript_delta>")?;
    Some((input, Some(transcript)))
}

fn voice_transcript(text: &str) -> Block {
    let mut block = Block {
        kind: BlockKind::VoiceTranscript,
        ..Block::default()
    };
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            block.text.push('\n');
        }
        let line = line
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        let turn = line
            .strip_prefix("user: ")
            .map(|text| ("You:", text))
            .or_else(|| {
                line.strip_prefix("assistant: ")
                    .map(|text| ("Codex:", text))
            });
        let Some((speaker, content)) = turn else {
            block.text.push_str(&line);
            continue;
        };
        let start = block.text.len();
        block.text.push_str(speaker);
        block.highlights.push((
            start..block.text.len(),
            Inline {
                bold: true,
                ..Inline::default()
            },
        ));
        block.text.push(' ');
        block.text.push_str(content);
    }
    block
}

fn claude_command(text: &str) -> Option<String> {
    // Claude records a display label alongside the slash-prefixed name.
    let (name, rest) = if let Some((_, rest)) = command_field(text, "message") {
        command_field(rest, "name")?
    } else {
        let (name, rest) = command_field(text, "name")?;
        let (_, rest) = command_field(rest, "message")?;
        (name, rest)
    };
    let name = name.trim();
    let command = name.strip_prefix('/')?;
    if command.is_empty()
        || command
            .contains(|ch: char| ch.is_whitespace() || ch == '<' || ch == '>')
    {
        return None;
    }
    let rest = rest.trim();
    if rest.is_empty() {
        return Some(name.to_owned());
    }
    // Arguments can contain literal closing tags. Only the last ends them.
    let args = rest
        .strip_prefix("<command-args>")?
        .strip_suffix("</command-args>")?
        .trim();
    Some(if args.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {args}")
    })
}

fn command_field<'a>(text: &'a str, field: &str) -> Option<(&'a str, &'a str)> {
    let (value, rest) = text
        .trim_start()
        .strip_prefix("<command-")?
        .strip_prefix(field)?
        .strip_prefix('>')?
        .split_once(&format!("</command-{field}>"))?;
    // A missing closing tag must not swallow a later command.
    (!value.contains("<command-")).then_some((value, rest))
}

fn image_block(item: &Value) -> Option<Block> {
    if !matches!(
        item["type"].as_str(),
        Some(
            "image"
                | "input_image"
                | "output_image"
                | "local_image"
                | "localImage"
        )
    ) {
        return None;
    }
    let target = ["image_url", "url", "path"]
        .into_iter()
        .find_map(|field| item[field].as_str().map(str::to_owned))
        .or_else(|| item["source"]["url"].as_str().map(str::to_owned))
        .or_else(|| {
            let source = &item["source"];
            let media = source["media_type"].as_str()?;
            let data = source["data"].as_str()?;
            Some(format!("data:{media};base64,{data}"))
        })?;
    Some(Block::image(String::new(), target))
}

fn load_image(
    target: &str,
    directory: &Path,
    remaining_pixels: u64,
    remaining_bytes: u64,
) -> Option<LoadedImage> {
    let byte_limit = remaining_bytes.min(MAX_IMAGE);
    if remaining_pixels == 0 || byte_limit == 0 {
        return None;
    }
    let bytes = if let Some(data) = target.strip_prefix("data:") {
        let (media, encoded) = data.split_once(";base64,")?;
        if !matches!(media, "image/png" | "image/jpeg" | "image/webp")
            || u64::try_from(encoded.len()).ok()? > byte_limit.div_ceil(3) * 4
        {
            return None;
        }
        STANDARD.decode(encoded).ok()?
    } else {
        let mut bytes = Vec::new();
        open_local_image(directory, target)?
            .take(byte_limit + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        bytes
    };
    if u64::try_from(bytes.len()).ok()? > byte_limit {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let display = match format {
        image::ImageFormat::Png => gpui::ImageFormat::Png,
        image::ImageFormat::Jpeg => gpui::ImageFormat::Jpeg,
        image::ImageFormat::WebP => gpui::ImageFormat::Webp,
        _ => return None,
    };
    let (width, height) =
        image::ImageReader::with_format(Cursor::new(&bytes), format)
            .into_dimensions()
            .ok()?;
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > remaining_pixels.min(8_000_000) {
        return None;
    }
    if format == image::ImageFormat::WebP {
        let decoder =
            image::codecs::webp::WebPDecoder::new(Cursor::new(&bytes)).ok()?;
        if decoder.has_animation() {
            // GPUI would retain all animation frames, while this budget
            // accounts for one decoded canvas per attachment.
            let first = image::DynamicImage::from_decoder(decoder).ok()?;
            let mut png = Cursor::new(Vec::new());
            first.write_to(&mut png, image::ImageFormat::Png).ok()?;
            let bytes = png.into_inner();
            return (u64::try_from(bytes.len()).ok()? <= byte_limit).then(
                || LoadedImage {
                    asset: Arc::new(gpui::Image::from_bytes(
                        gpui::ImageFormat::Png,
                        bytes,
                    )),
                    pixels,
                    width,
                    height,
                },
            );
        }
    }
    Some(LoadedImage {
        asset: Arc::new(gpui::Image::from_bytes(display, bytes)),
        pixels,
        width,
        height,
    })
}

#[cfg(unix)]
fn open_local_image(directory: &Path, target: &str) -> Option<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::path::Component;

    if target.contains("://") {
        return None;
    }
    let path = Path::new(target);
    let relative = if path.is_absolute() {
        path.strip_prefix(directory).ok()?
    } else {
        path
    };
    let flags =
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut parent = open(
        directory,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let mut components = relative
        .components()
        .filter(|part| *part != Component::CurDir)
        .peekable();
    while let Some(Component::Normal(name)) = components.next() {
        if components.peek().is_none() {
            let file =
                File::from(openat(&parent, name, flags, Mode::empty()).ok()?);
            return file.metadata().ok()?.is_file().then_some(file);
        }
        parent =
            openat(&parent, name, flags | OFlags::DIRECTORY, Mode::empty())
                .ok()?;
    }
    None
}

#[cfg(not(unix))]
fn open_local_image(_: &Path, _: &str) -> Option<File> {
    None
}
