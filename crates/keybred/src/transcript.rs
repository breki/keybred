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

pub(crate) use activity::{ClaudeCall, ToolEvent, ToolKind, ToolResult};

use crate::agent_session::{AgentSession, CodexReference};
use crate::session::TabProgram;
use crate::session_catalog::transcript_path;

const MAX_RECORD: u64 = 8 * 1024 * 1024;
const MAX_IMAGE: u64 = 4 * 1024 * 1024;
const MAX_TRANSCRIPT_IMAGE_PIXELS: u64 = 24_000_000;
const MAX_TRANSCRIPT_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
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
    pub(crate) image: Option<Arc<gpui::Image>>,
    pub(crate) activity: Option<Box<ToolEvent>>,
    image_target: Option<String>,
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
    image_pixels: u64,
    image_bytes: u64,
}

impl TranscriptReader {
    pub(crate) fn poll(
        &mut self,
        mut agent: Option<AgentSession>,
        hint: Option<(CodexReference, bool)>,
        directory: &Path,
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
            && self
                .last_lookup
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(2))
        {
            self.path = transcript_path(agent);
            self.last_lookup = Some(Instant::now());
        }
        if let Some(path) = &self.path {
            match self.reader.read(path, agent.program) {
                Ok(mut update) => {
                    if update.reset {
                        self.image_pixels = 0;
                        self.image_bytes = 0;
                    }
                    for block in update
                        .messages
                        .iter_mut()
                        .flat_map(|message| &mut message.blocks)
                    {
                        if let Some(target) = block.image_target.take()
                            && let Some((image, pixels)) = load_image(
                                &target,
                                directory,
                                MAX_TRANSCRIPT_IMAGE_PIXELS - self.image_pixels,
                                MAX_TRANSCRIPT_IMAGE_BYTES - self.image_bytes,
                            )
                        {
                            self.image_pixels += pixels;
                            self.image_bytes += image.bytes().len() as u64;
                            block.image = Some(image);
                        }
                    }
                    update.reset |= changed;
                    return update;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    self.path = None;
                    self.reader = LogReader::default();
                    self.image_pixels = 0;
                    self.image_bytes = 0;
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

#[derive(Clone, Copy, Default)]
struct LogReader {
    offset: u64,
    skipping: bool,
    previous_codex_message: Option<MessageStamp>,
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
        let mut next = if reset { Self::default() } else { *self };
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
                && let Some(message) = message(program, &record)
                && (program != TabProgram::Codex
                    || message
                        .blocks
                        .iter()
                        .any(|block| block.activity.is_some())
                    || !next.duplicate_message(&record, &message))
            {
                messages.push(message);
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

fn codex_special_message(kind: &str, record: &Value) -> Option<Message> {
    let payload = &record["payload"];
    let item = &payload["item"];
    if kind == "response_item"
        && let Some(event) = ToolEvent::codex(payload)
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
    let mut message = decode_message(program, record)?;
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

fn decode_message(program: TabProgram, record: &Value) -> Option<Message> {
    let kind = record["type"].as_str()?;
    let payload = &record["payload"];
    let item = &payload["item"];
    if program == TabProgram::Codex
        && let Some(message) = codex_special_message(kind, record)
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
    let mut blocks = match content {
        Value::String(text) => markdown::parse(text),
        Value::Array(items) => structured_content(program, items, record),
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
            content_blocks(item)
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

fn content_blocks(item: &Value) -> Vec<Block> {
    match item["type"].as_str() {
        Some("Text" | "text" | "input_text" | "output_text") => {
            item["text"].as_str().map_or_else(Vec::new, markdown::parse)
        }
        Some("image" | "input_image" | "local_image" | "localImage") => {
            let target = ["image_url", "url", "path"]
                .into_iter()
                .find_map(|field| item[field].as_str().map(str::to_owned))
                .or_else(|| item["source"]["url"].as_str().map(str::to_owned))
                .or_else(|| {
                    let source = &item["source"];
                    let media = source["media_type"].as_str()?;
                    let data = source["data"].as_str()?;
                    Some(format!("data:{media};base64,{data}"))
                });
            target.map_or_else(Vec::new, |target| {
                vec![Block::image(String::new(), target)]
            })
        }
        _ => Vec::new(),
    }
}

fn load_image(
    target: &str,
    directory: &Path,
    remaining_pixels: u64,
    remaining_bytes: u64,
) -> Option<(Arc<gpui::Image>, u64)> {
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
    (pixels > 0 && pixels <= remaining_pixels.min(8_000_000))
        .then(|| (Arc::new(gpui::Image::from_bytes(display, bytes)), pixels))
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
