//! Metadata discovery, transcript parsing and per-file caching adapted from
//! Sessionary (813d1ad, MIT, copyright 2026 Igor Brejc).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::agent_session::{AgentSession, codex_home};
use crate::session::TabProgram;

const MAX_RECORD: u64 = 8 * 1024 * 1024;
pub(crate) const MAX_RESULTS: usize = 200;
const CACHE_PARSER_VERSION: u8 = 1;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct SessionSummary {
    pub(crate) program: TabProgram,
    pub(crate) id: Uuid,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) title: String,
    pub(crate) activity: Option<i64>,
    title_rank: u8,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Fingerprint {
    modified: SystemTime,
    size: u64,
}

impl Fingerprint {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::symlink_metadata(path).ok()?;
        metadata.is_file().then_some(Self {
            modified: metadata.modified().ok()?,
            size: metadata.len(),
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Cached {
    #[serde(default)]
    parser_version: u8,
    fingerprint: Fingerprint,
    program: TabProgram,
    summary: Option<SessionSummary>,
}

type Cache = BTreeMap<PathBuf, Cached>;

impl SessionSummary {
    pub(crate) fn named_title(&self) -> Option<&str> {
        (self.title_rank > 0).then_some(self.title.as_str())
    }
}

pub(crate) fn scan(cache_path: Option<&Path>) -> Vec<SessionSummary> {
    let mut results = scan_roots(
        codex_home().as_deref(),
        claude_home().as_deref(),
        cache_path,
    );
    results.truncate(MAX_RESULTS);
    results
}

pub(crate) fn titles(
    wanted: &BTreeSet<(TabProgram, Uuid)>,
    cache_path: Option<&Path>,
) -> BTreeMap<(TabProgram, Uuid), String> {
    scan_filtered(
        codex_home().as_deref(),
        claude_home().as_deref(),
        cache_path,
        Some(wanted),
    )
    .into_iter()
    .filter_map(|summary| {
        Some((
            (summary.program, summary.id),
            summary.named_title()?.to_owned(),
        ))
    })
    .collect()
}

fn filename_id(program: TabProgram, path: &Path) -> Option<Uuid> {
    let name = path.file_stem()?.to_str()?;
    let id = if program == TabProgram::Codex {
        name.get(name.len().checked_sub(36)?..)?
    } else {
        name
    };
    Uuid::parse_str(id).ok()
}

fn claude_home() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            Some(PathBuf::from(std::env::var_os(home)?).join(".claude"))
        })
}

pub(crate) fn transcript_path(agent: AgentSession) -> Option<PathBuf> {
    let id = agent.id?;
    let (home, roots) = match agent.program {
        TabProgram::Codex => {
            (codex_home()?, &["sessions", "archived_sessions"][..])
        }
        TabProgram::Claude => (claude_home()?, &["projects"][..]),
        TabProgram::Shell => return None,
    };
    let claude_name = format!("{id}.jsonl");
    let codex_suffix = format!("-{claude_name}");
    for root in roots {
        if let Some(path) =
            files(&home.join(root)).into_iter().rev().find(|path| {
                path.file_name().and_then(|name| name.to_str()).is_some_and(
                    |name| {
                        if agent.program == TabProgram::Claude {
                            name == claude_name
                        } else {
                            name.starts_with("rollout-")
                                && name.ends_with(&codex_suffix)
                        }
                    },
                )
            })
        {
            return Some(path);
        }
    }
    None
}

fn scan_roots(
    codex: Option<&Path>,
    claude: Option<&Path>,
    cache_path: Option<&Path>,
) -> Vec<SessionSummary> {
    scan_filtered(codex, claude, cache_path, None)
}

fn scan_filtered(
    codex: Option<&Path>,
    claude: Option<&Path>,
    cache_path: Option<&Path>,
    wanted: Option<&BTreeSet<(TabProgram, Uuid)>>,
) -> Vec<SessionSummary> {
    let mut previous: Cache = cache_path
        .and_then(|path| fs::read(path).ok())
        .and_then(|contents| serde_json::from_slice(&contents).ok())
        .unwrap_or_default();
    let mut cache = Cache::new();
    let mut sessions = BTreeMap::new();
    let mut indices = Vec::new();
    for (program, home, folder) in [
        (TabProgram::Codex, codex, "sessions"),
        (
            TabProgram::Codex,
            codex.filter(|_| wanted.is_some()),
            "archived_sessions",
        ),
        (TabProgram::Claude, claude, "projects"),
    ] {
        let Some(home) = home else { continue };
        for path in files(&home.join(folder)) {
            if program == TabProgram::Claude
                && path
                    .file_name()
                    .is_some_and(|name| name == "sessions-index.json")
            {
                indices.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
                && wanted.is_none_or(|wanted| {
                    filename_id(program, &path)
                        .is_some_and(|id| wanted.contains(&(program, id)))
                })
                && let Some(summary) =
                    cached_summary(program, &path, &mut previous, &mut cache)
            {
                merge(&mut sessions, summary);
            }
        }
    }
    if let Some(home) = codex {
        visit_lines(&home.join("session_index.jsonl"), |value| {
            enrich(&mut sessions, TabProgram::Codex, value);
            true
        });
    }
    for path in indices {
        if let Some(value) = read_index(&path)
            && let Some(entries) = value["entries"].as_array()
        {
            for entry in entries {
                enrich(&mut sessions, TabProgram::Claude, entry);
            }
        }
    }
    if let Some(path) = cache_path
        && let Err(error) = save_cache(path, &cache)
    {
        eprintln!("save session catalog cache: {error}");
    }
    let mut results: Vec<_> = sessions
        .into_values()
        .filter(|session| {
            wanted.is_some()
                || session
                    .directory
                    .as_ref()
                    .is_some_and(|path| path.is_absolute())
        })
        .collect();
    results.sort_by_key(|session| std::cmp::Reverse(session.activity));
    results
}

fn read_index(path: &Path) -> Option<Value> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_RECORD + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_RECORD {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn save_cache(path: &Path, cache: &Cache) -> std::io::Result<()> {
    let parent = path.parent().expect("session cache is in the profile");
    fs::create_dir_all(parent)?;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut pending, cache)?;
    pending.flush()?;
    pending.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn cached_summary(
    program: TabProgram,
    path: &Path,
    previous: &mut Cache,
    cache: &mut Cache,
) -> Option<SessionSummary> {
    let before = Fingerprint::read(path);
    if let Some(entry) = previous.remove(path)
        && entry.parser_version == CACHE_PARSER_VERSION
        && entry.program == program
        && before.as_ref() == Some(&entry.fingerprint)
    {
        let summary = entry.summary.clone();
        cache.insert(path.to_owned(), entry);
        return summary;
    }
    let summary = read_summary(program, path);
    if let Some(fingerprint) = before
        && Some(&fingerprint) == Fingerprint::read(path).as_ref()
    {
        cache.insert(
            path.to_owned(),
            Cached {
                parser_version: CACHE_PARSER_VERSION,
                fingerprint,
                program,
                summary: summary.clone(),
            },
        );
    }
    summary
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut queue = vec![(root.to_owned(), 0)];
    while let Some((directory, depth)) = queue.pop() {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_file() {
                found.push(entry.path());
            } else if kind.is_dir()
                && entry.file_name() != "subagents"
                && depth < 24
            {
                queue.push((entry.path(), depth + 1));
            }
        }
    }
    found.sort_unstable();
    found
}

fn visit_lines(path: &Path, mut visit: impl FnMut(&Value) -> bool) {
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader
            .by_ref()
            .take(MAX_RECORD + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(size) if size as u64 > MAX_RECORD => {
                if !line.ends_with(b"\n") && reader.skip_until(b'\n').is_err() {
                    break;
                }
            }
            Ok(_) => {
                if let Ok(value) = serde_json::from_slice(&line)
                    && !visit(&value)
                {
                    break;
                }
            }
        }
    }
}

fn read_summary(program: TabProgram, path: &Path) -> Option<SessionSummary> {
    let mut summary = None;
    visit_lines(path, |value| {
        if value["isSidechain"] == true
            || value.pointer("/payload/source/subagent").is_some()
        {
            summary = None;
            return false;
        }
        record(program, value, &mut summary);
        true
    });
    summary
}

fn record(
    program: TabProgram,
    value: &Value,
    summary: &mut Option<SessionSummary>,
) {
    let kind = value["type"].as_str().unwrap_or_default();
    let meta = if program == TabProgram::Codex
        && matches!(kind, "session_meta" | "turn_context")
    {
        &value["payload"]
    } else {
        value
    };
    let id = (match program {
        TabProgram::Codex if kind == "session_meta" => meta["id"].as_str(),
        TabProgram::Claude => value["sessionId"].as_str(),
        _ => None,
    })
    .and_then(|id| Uuid::parse_str(id).ok());
    if summary.is_none()
        && let Some(id) = id
    {
        *summary = Some(SessionSummary {
            program,
            id,
            directory: None,
            title: "Untitled session".into(),
            activity: None,
            title_rank: 0,
        });
    }
    let Some(summary) = summary else { return };
    if id.is_some_and(|id| id != summary.id) {
        return;
    }
    if let Some(cwd) = meta["cwd"].as_str().filter(|cwd| !cwd.trim().is_empty())
    {
        summary.directory = Some(PathBuf::from(cwd));
    }
    let active = match program {
        TabProgram::Codex => {
            matches!(kind, "session_meta" | "response_item" | "event_msg")
        }
        TabProgram::Claude => {
            matches!(kind, "user" | "assistant" | "progress" | "attachment")
        }
        TabProgram::Shell => false,
    };
    if active {
        let activity = timestamp(&value["timestamp"])
            .or_else(|| timestamp(&meta["timestamp"]));
        summary.activity = summary.activity.max(activity);
    }
    if matches!(kind, "summary" | "ai-title" | "custom-title") {
        for (field, rank) in
            [("summary", 1), ("aiTitle", 2), ("customTitle", 3)]
        {
            apply_title(summary, &meta[field], rank);
        }
    }
}

fn timestamp(value: &Value) -> Option<i64> {
    Some(value.as_str()?.parse::<Timestamp>().ok()?.as_millisecond())
}

fn apply_title(summary: &mut SessionSummary, value: &Value, rank: u8) {
    if let Some(title) = value.as_str().filter(|_| rank >= summary.title_rank) {
        let title: String = title
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        if !title.is_empty() {
            summary.title = title;
            summary.title_rank = rank;
        }
    }
}

fn merge(
    sessions: &mut BTreeMap<(TabProgram, Uuid), SessionSummary>,
    mut summary: SessionSummary,
) {
    let key = (summary.program, summary.id);
    if let Some(mut old) = sessions.remove(&key) {
        if old.activity > summary.activity {
            std::mem::swap(&mut old, &mut summary);
        }
        summary.directory = summary.directory.or(old.directory);
        if old.title_rank > summary.title_rank {
            summary.title = old.title;
            summary.title_rank = old.title_rank;
        }
    }
    sessions.insert(key, summary);
}

fn enrich(
    sessions: &mut BTreeMap<(TabProgram, Uuid), SessionSummary>,
    program: TabProgram,
    value: &Value,
) {
    let id = value["id"]
        .as_str()
        .or_else(|| value["sessionId"].as_str())
        .and_then(|id| Uuid::parse_str(id).ok());
    let Some(summary) = id.and_then(|id| sessions.get_mut(&(program, id)))
    else {
        return;
    };
    for (field, rank) in
        [("summary", 1), ("thread_name", 3), ("customTitle", 3)]
    {
        apply_title(summary, &value[field], rank);
    }
    if summary.directory.is_none() {
        summary.directory = value["projectPath"].as_str().map(PathBuf::from);
    }
    if summary.activity.is_none() {
        summary.activity = timestamp(&value["modified"])
            .or_else(|| timestamp(&value["updated_at"]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write_records(path: &Path, values: &[Value]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::create(path).unwrap();
        for value in values {
            writeln!(file, "{value}").unwrap();
        }
    }

    #[test]
    fn title_lookup_reads_requested_sessions_with_or_without_a_folder() {
        let root = tempfile::tempdir().unwrap();
        let codex = root.path().join("codex");
        let claude = root.path().join("claude");
        let codex_id = Uuid::from_u128(1);
        let claude_id = Uuid::from_u128(2);
        let untitled_id = Uuid::from_u128(3);
        write_records(
            &codex.join(format!("archived_sessions/rollout-{codex_id}.jsonl")),
            &[json!({"type":"session_meta","payload":{"id":codex_id}})],
        );
        write_records(
            &codex.join("session_index.jsonl"),
            &[json!({"id":codex_id,"thread_name":"Archived title"})],
        );
        write_records(
            &claude.join(format!("projects/example/{claude_id}.jsonl")),
            &[
                json!({"type":"custom-title","sessionId":claude_id,"customTitle":"Claude title"}),
            ],
        );
        write_records(
            &claude.join(format!("projects/example/{untitled_id}.jsonl")),
            &[json!({"type":"user","sessionId":untitled_id})],
        );
        let wanted = BTreeSet::from([
            (TabProgram::Codex, codex_id),
            (TabProgram::Claude, untitled_id),
        ]);
        let results =
            scan_filtered(Some(&codex), Some(&claude), None, Some(&wanted));
        assert_eq!(results.len(), 2);
        assert_eq!(
            results
                .iter()
                .find(|summary| summary.id == codex_id)
                .unwrap()
                .named_title(),
            Some("Archived title")
        );
        assert_eq!(
            results
                .iter()
                .find(|summary| summary.id == untitled_id)
                .unwrap()
                .named_title(),
            None
        );
        assert_eq!(
            filename_id(TabProgram::Claude, Path::new("unexpected.jsonl")),
            None
        );
    }

    #[test]
    fn scans_providers_by_activity_and_keeps_transcript_bodies_out_of_the_cache()
     {
        let root = tempfile::tempdir().unwrap();
        let codex = root.path().join("codex");
        let claude = root.path().join("claude");
        let work = root.path().join("work");
        let codex_id = Uuid::from_u128(1);
        let claude_id = Uuid::from_u128(2);
        write_records(
            &codex.join("sessions/2026/12/15/rollout.jsonl"),
            &[
                json!({"type":"session_meta","timestamp":"2026-12-15T10:00:00+02:00","payload":{"id":codex_id,"cwd":work}}),
                json!({"type":"response_item","timestamp":"2026-12-15T08:30:00Z","payload":{"content":"private fixture prompt"}}),
            ],
        );
        write_records(
            &codex.join("session_index.jsonl"),
            &[
                json!({"id":codex_id,"thread_name":"Codex inventory title"}),
                json!({"id":"unknown","thread_name":"Ignore"}),
            ],
        );
        write_records(
            &claude.join("projects/example/main.jsonl"),
            &[
                json!({"type":"user","sessionId":claude_id,"timestamp":"2026-12-15T09:00:00Z","cwd":work}),
                json!({"type":"custom-title","sessionId":claude_id,"customTitle":"Claude\n title"}),
                json!({"type":"user","sessionId":Uuid::from_u128(9),"cwd":"relative"}),
            ],
        );
        write_records(
            &claude.join("projects/example/subagents/subagent.jsonl"),
            &[json!({"type":"user","sessionId":Uuid::from_u128(3),"cwd":work})],
        );
        write_records(
            &claude.join("projects/example/sidechain.jsonl"),
            &[
                json!({"type":"user","sessionId":Uuid::from_u128(4),"cwd":work,"isSidechain":true}),
            ],
        );
        write_records(
            &codex.join("archived_sessions/archived.jsonl"),
            &[
                json!({"type":"session_meta","payload":{"id":Uuid::from_u128(5),"cwd":work}}),
            ],
        );
        let cache = root.path().join("cache/sessions.json");
        for _ in 0..2 {
            let sessions =
                scan_roots(Some(&codex), Some(&claude), Some(&cache));
            let ids: Vec<_> =
                sessions.iter().map(|session| session.id).collect();
            assert_eq!(ids, [claude_id, codex_id]);
            assert_eq!(sessions[0].title, "Claude title");
            assert_eq!(sessions[1].title, "Codex inventory title");
            assert_eq!(sessions[0].directory.as_deref(), Some(work.as_path()));
        }
        assert!(
            !fs::read_to_string(cache)
                .unwrap()
                .contains("private fixture prompt")
        );
    }

    #[test]
    fn reads_metadata_after_an_oversized_record() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("transcript.jsonl");
        let mut bytes = vec![b'x'; usize::try_from(MAX_RECORD).unwrap()];
        bytes.push(b'\n');
        bytes.extend_from_slice(b"{}\n");
        bytes.extend(vec![b'x'; usize::try_from(MAX_RECORD).unwrap() + 1]);
        bytes.extend_from_slice(b"\n{\"title\":\"Later metadata\"}\n");
        fs::write(&path, bytes).unwrap();
        let mut records = Vec::new();
        visit_lines(&path, |value| {
            records.push(value.clone());
            true
        });
        assert_eq!(records, [json!({}), json!({"title": "Later metadata"})]);
    }

    #[test]
    fn changed_and_deleted_histories_invalidate_cached_metadata() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("projects/work/test.jsonl");
        let id = Uuid::from_u128(1);
        let header = json!({"type":"user","sessionId":id,"cwd":root.path(),"timestamp":"2026-12-15T10:00:00Z"});
        let mut fresh = Cache::new();
        write_records(&path, std::slice::from_ref(&header));
        let first = cached_summary(
            TabProgram::Claude,
            &path,
            &mut Cache::new(),
            &mut fresh,
        )
        .unwrap();
        fresh
            .get_mut(&path)
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .title = "From cache".into();
        let mut next = Cache::new();
        let reused =
            cached_summary(TabProgram::Claude, &path, &mut fresh, &mut next)
                .unwrap();
        assert_eq!(reused.title, "From cache");
        write_records(
            &path,
            &[
                header,
                json!({"type":"assistant","sessionId":id,"timestamp":"2026-12-15T10:10:00Z"}),
            ],
        );
        let last =
            cached_summary(TabProgram::Claude, &path, &mut next, &mut fresh)
                .unwrap();
        assert!(last.activity > first.activity);
        assert_eq!(last.title, "Untitled session");
        fs::remove_file(path).unwrap();
        assert!(scan_roots(None, Some(root.path()), None).is_empty());
    }

    #[test]
    fn duplicate_rollouts_and_claude_index_preserve_the_best_metadata() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("projects/work");
        let id = Uuid::from_u128(1);
        write_records(
            &folder.join("a.jsonl"),
            &[
                json!({"type":"custom-title","sessionId":id,"customTitle":"Better title"}),
            ],
        );
        write_records(
            &folder.join("b.jsonl"),
            &[json!({"type":"user","sessionId":id,"timestamp":"invalid"})],
        );
        fs::write(folder.join("sessions-index.json"), json!({"entries":[
            {"sessionId":id,"projectPath":root.path(),"summary":"Lower ranked","modified":"2026-12-15T08:00:00Z"}
        ]}).to_string()).unwrap();
        let results = scan_roots(None, Some(root.path()), None);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Better title");
        assert_eq!(results[0].directory.as_deref(), Some(root.path()));
        assert!(results[0].activity.is_some());
    }
}
