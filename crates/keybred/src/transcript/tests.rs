use super::*;
use serde_json::json;
use std::io::Write;

#[test]
fn follows_complete_records_and_resets_after_truncation() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = LogReader::default();
    let first = json!({
        "type":"user",
        "message":{"role":"user","content":"First paragraph\n\nSecond paragraph"}
    });
    write!(file, "{first}").unwrap();
    let update = reader.read(file.path(), TabProgram::Claude).unwrap();
    assert!(update.messages.is_empty());
    writeln!(file).unwrap();
    let update = reader.read(file.path(), TabProgram::Claude).unwrap();
    assert_eq!(update.messages[0].blocks.len(), 2);
    assert!(
        reader
            .read(file.path(), TabProgram::Claude)
            .unwrap()
            .messages
            .is_empty()
    );

    file.as_file_mut().set_len(0).unwrap();
    let update = reader.read(file.path(), TabProgram::Claude).unwrap();
    assert!(update.reset);
    assert!(update.messages.is_empty());
}

#[test]
fn log_rewrites_at_or_above_the_old_length_restart_from_the_beginning() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = LogReader::default();
    for (index, text) in ["First reply", "Other reply", "A longer replacement"]
        .into_iter()
        .enumerate()
    {
        let record = json!({"type":"assistant","message":{"content":text}});
        std::fs::write(file.path(), format!("{record}\n")).unwrap();
        let update = reader.read(file.path(), TabProgram::Claude).unwrap();
        assert_eq!(update.reset, index > 0);
        assert_eq!(update.messages[0].blocks[0].text, text);
    }
}

#[test]
fn codex_skips_injected_context_and_duplicate_assistant_events() {
    let prompt = json!({
        "type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"UserMessage","content":[{"type":"text","text":"Hello"}]
        }}
    });
    let context = json!({
        "type":"response_item","payload":{"type":"message",
            "role":"user","content":[{"type":"input_text","text":"Injected context"}]
        }
    });
    let response = json!({
        "type":"response_item","payload":{"type":"message","role":"assistant",
            "content":[{"type":"output_text","text":"**Answer**"}]
        }
    });
    assert_eq!(
        message(TabProgram::Codex, &prompt).unwrap().role,
        Role::User
    );
    assert!(message(TabProgram::Codex, &context).is_none());
    let duplicate = json!({
        "type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"AgentMessage","content":[{"type":"Text","text":"Answer"}]
        }}
    });
    let mut reader = LogReader::default();
    assert!(!reader.duplicate_message(
        &response,
        &message(TabProgram::Codex, &response).unwrap(),
    ));
    assert!(reader.duplicate_message(
        &duplicate,
        &message(TabProgram::Codex, &duplicate).unwrap(),
    ));
    let response = message(TabProgram::Codex, &response).unwrap();
    assert_eq!(response.role, Role::Assistant);
    assert_eq!(response.blocks[0].text, "Answer");
    assert_eq!(response.blocks[0].highlights.len(), 1);
}

#[test]
fn markdown_preserves_block_boundaries_and_inline_style() {
    let blocks =
        markdown::parse("# Heading\n\n> A *quote*\n\n```rust\nlet x = 1;\n```");
    assert_eq!(blocks[0].kind, BlockKind::Heading);
    assert_eq!(blocks[1].kind, BlockKind::Quote);
    assert_eq!(blocks[1].text, "A quote");
    assert!(blocks[1].highlights[0].1.italic);
    assert_eq!(blocks[2].kind, BlockKind::Code);
    assert_eq!(blocks[2].text, "let x = 1;\n");
}

#[test]
fn images_load_from_embedded_data_and_the_working_directory() {
    let directory = tempfile::tempdir().unwrap();
    let bytes = include_bytes!("../../assets/keybred.png");
    std::fs::write(directory.path().join("example.png"), bytes).unwrap();
    let embedded = format!("data:image/png;base64,{}", STANDARD.encode(bytes));
    assert!(
        load_image(
            &embedded,
            directory.path(),
            MAX_TRANSCRIPT_IMAGE_PIXELS,
            MAX_TRANSCRIPT_IMAGE_BYTES
        )
        .is_some()
    );
    #[cfg(unix)]
    assert!(
        load_image(
            "example.png",
            directory.path(),
            MAX_TRANSCRIPT_IMAGE_PIXELS,
            MAX_TRANSCRIPT_IMAGE_BYTES,
        )
        .is_some()
    );
    assert!(
        load_image(
            "example.png",
            directory.path(),
            1,
            MAX_TRANSCRIPT_IMAGE_BYTES
        )
        .is_none()
    );
    assert!(
        load_image(
            "example.png",
            directory.path(),
            MAX_TRANSCRIPT_IMAGE_PIXELS,
            1
        )
        .is_none()
    );
    assert!(
        load_image(
            "https://example.test/a.png",
            directory.path(),
            MAX_TRANSCRIPT_IMAGE_PIXELS,
            MAX_TRANSCRIPT_IMAGE_BYTES,
        )
        .is_none()
    );
    let elsewhere = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(elsewhere.path(), bytes).unwrap();
    assert!(
        load_image(
            elsewhere.path().to_str().unwrap(),
            directory.path(),
            MAX_TRANSCRIPT_IMAGE_PIXELS,
            MAX_TRANSCRIPT_IMAGE_BYTES,
        )
        .is_none()
    );
}

#[test]
fn animated_webp_attachments_keep_only_the_first_frame() {
    let target = concat!(
        "data:image/webp;base64,",
        "UklGRoQAAABXRUJQVlA4WAoAAAACAAAAAQAAAQAAQU5JTQYAAAAAAAAAAABBTk1G",
        "KAAAAAAAAAAAAAEAAAEAAGQAAAJWUDhMDwAAAC8BQAAABxD9j/4HIqL/AQBBTk1G",
        "KAAAAAAAAAAAAAEAAAEAAGQAAABWUDhMDwAAAC8BQAAABxDR//4HIqL/AQA="
    );
    let image = load_image(target, Path::new("."), 4, 1024).unwrap();
    assert_eq!(image.pixels, 4);
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(
        image::guess_format(image.asset.bytes()).unwrap(),
        image::ImageFormat::Png
    );
    let frame = image::load_from_memory(image.asset.bytes())
        .unwrap()
        .to_rgb8();
    assert_eq!(frame.get_pixel(0, 0).0, [255, 0, 0]);
}

#[cfg(unix)]
#[test]
fn local_images_refuse_symlinks_and_parent_components() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("example.png");
    std::fs::write(&file, include_bytes!("../../assets/keybred.png")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("alias"))
        .unwrap();
    std::os::unix::fs::symlink(&file, root.path().join("image.png")).unwrap();
    std::fs::create_dir(root.path().join("nested")).unwrap();
    std::fs::copy(&file, root.path().join("nested/example.png")).unwrap();
    assert!(open_local_image(root.path(), "./nested/example.png").is_some());
    assert!(
        open_local_image(root.path(), "nested/../nested/example.png").is_none()
    );
    assert!(open_local_image(root.path(), "alias/example.png").is_none());
    assert!(open_local_image(root.path(), "image.png").is_none());
    assert!(open_local_image(root.path(), "nested").is_none());
}

#[test]
fn codex_reads_legacy_assistant_replies_and_generated_images() {
    let legacy = json!({
        "type":"event_msg","payload":{"type":"agent_message","message":"Old reply"}
    });
    let reply = message(TabProgram::Codex, &legacy).unwrap();
    assert_eq!(reply.role, Role::Assistant);
    assert_eq!(reply.blocks[0].text, "Old reply");

    let encoded = STANDARD.encode(include_bytes!("../../assets/keybred.png"));
    let legacy = json!({
        "type":"event_msg","payload":{"type":"image_generation_end","call_id":"image",
            "status":"completed","result":encoded}
    });
    let current = json!({
        "type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"Extension","kind":"image_gen.generation","id":"image",
            "status":"completed","result":encoded
        }}
    });
    let mut reader = LogReader::default();
    for (record, duplicate) in [(&legacy, false), (&current, true)] {
        let reply = message(TabProgram::Codex, record).unwrap();
        assert_eq!(reply.key.as_deref(), Some("image"));
        assert_eq!(reply.role, Role::Assistant);
        assert_eq!(reader.duplicate_message(record, &reply), duplicate);
        assert!(
            load_image(
                reply.blocks[0].image_target.as_deref().unwrap(),
                Path::new("."),
                MAX_TRANSCRIPT_IMAGE_PIXELS,
                MAX_TRANSCRIPT_IMAGE_BYTES,
            )
            .is_some()
        );
    }
    let saved = json!({
        "type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"Extension","kind":"image_gen.generation","id":"saved",
            "status":"completed","savedPath":"result.png"
        }}
    });
    let saved = message(TabProgram::Codex, &saved).unwrap();
    assert_eq!(saved.blocks[0].image_target.as_deref(), Some("result.png"));
}

#[test]
fn codex_keeps_identical_messages_with_different_stable_ids() {
    let raw = json!({"type":"response_item","payload":{
        "type":"message","role":"assistant","id":"first",
        "content":[{"type":"output_text","text":"Done"}]
    }});
    let complete = json!({"type":"event_msg","payload":{
        "type":"item_completed","item":{"type":"AgentMessage","id":"second","content":[
            {"type":"Text","text":"Done"}
        ]}
    }});
    let mut reader = LogReader::default();
    for record in [raw, complete] {
        let reply = message(TabProgram::Codex, &record).unwrap();
        assert!(!reader.duplicate_message(&record, &reply));
    }
}

#[cfg(unix)]
#[test]
fn replacing_a_log_resets_even_when_sampled_edges_are_unchanged() {
    use std::fmt::Write as _;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("transcript.jsonl");
    let replacement = root.path().join("replacement.jsonl");
    let records = |text| {
        let mut lines = String::new();
        for body in ["First repeated prefix", text, "Last repeated suffix"] {
            writeln!(
                lines,
                "{}",
                json!({"type":"user","message":{"content":body}})
            )
            .unwrap();
        }
        lines
    };
    std::fs::write(&path, records("First middle")).unwrap();
    let mut reader = LogReader::default();
    let initial = reader.read(&path, TabProgram::Claude).unwrap();
    assert_eq!(initial.messages[1].blocks[0].text, "First middle");
    std::fs::write(&replacement, records("Other middle")).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    let update = reader.read(&path, TabProgram::Claude).unwrap();
    assert!(update.reset);
    assert_eq!(update.messages[1].blocks[0].text, "Other middle");
}

#[test]
fn codex_keeps_one_copy_when_both_prompt_events_are_logged() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = LogReader::default();
    let legacy = json!({
        "type":"event_msg","payload":{"type":"user_message","message":"Hello"}
    });
    let current = json!({
        "type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"UserMessage","content":[{"type":"text","text":"Hello"}]
        }}
    });
    writeln!(file, "{legacy}\n{current}\n{current}").unwrap();
    let update = reader.read(file.path(), TabProgram::Codex).unwrap();
    assert_eq!(update.messages.len(), 2);
}

#[test]
fn realtime_delegation_shows_only_the_new_codex_prompt_once() {
    let text = concat!(
        "<realtime_delegation>\n",
        "<input>Check **this** file.</input>\n",
        "<transcript_delta>assistant: Earlier reply\n",
        "user: Check **this** file.</transcript_delta>\n",
        "</realtime_delegation>"
    );
    let legacy = json!({
        "type":"event_msg","payload":{"type":"user_message","message":text,
            "local_images":["example.png"]}
    });
    let current = json!({
        "type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"UserMessage","content":[
                {"type":"Text","text":text},
                {"type":"local_image","path":"example.png"}
            ]
        }}
    });
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "{legacy}\n{current}").unwrap();
    let update = LogReader::default()
        .read(file.path(), TabProgram::Codex)
        .unwrap();
    assert_eq!(update.messages.len(), 1);
    let blocks = &update.messages[0].blocks;
    assert_eq!(blocks.len(), 3);
    assert_eq!(blocks[0].text, "Check this file.");
    assert!(blocks[0].highlights[0].1.bold);
    assert_eq!(blocks[1].kind, BlockKind::VoiceTranscript);
    assert_eq!(
        blocks[1].text,
        "Codex: Earlier reply\nYou: Check **this** file."
    );
    assert_eq!(blocks[2].image_target.as_deref(), Some("example.png"));
}

#[test]
fn realtime_delegation_keeps_continuations_and_decodes_entities_once() {
    let text = concat!(
        "<realtime_delegation><input>Why?</input>",
        "<transcript_delta>user: A &lt; B &amp; C\n",
        "continued\nassistant: Use &amp;lt; literally.\n",
        "user: Why?</transcript_delta></realtime_delegation>"
    );
    let record = json!({
        "type":"event_msg","payload":{"type":"user_message","message":text}
    });
    let result = message(TabProgram::Codex, &record).unwrap();
    assert_eq!(result.blocks.len(), 2);
    let context = &result.blocks[1];
    assert_eq!(
        context.text,
        "You: A < B & C\ncontinued\nCodex: Use &lt; literally.\nYou: Why?"
    );
    assert_eq!(context.highlights.len(), 3);
    assert!(context.highlights.iter().all(|(_, style)| style.bold));
}

#[test]
fn realtime_delegation_accepts_input_without_a_transcript() {
    for source in ["", "<source>transcript_tail_flush</source>\n"] {
        let text = format!(
            "<realtime_delegation>\n{source}  \
             <input>Compare a &lt; b &amp; c &gt; d</input>\n\
             </realtime_delegation>"
        );
        let record = json!({
            "type":"event_msg","payload":{"type":"user_message","message":text}
        });
        let result = message(TabProgram::Codex, &record).unwrap();
        assert_eq!(result.blocks.len(), 1);
        assert_eq!(result.blocks[0].text, "Compare a < b & c > d");
    }
}

#[test]
fn realtime_delegation_preserves_other_text_and_incomplete_wrappers() {
    let wrapper = concat!(
        "<realtime_delegation><input>New prompt</input>",
        "<transcript_delta>Context</transcript_delta></realtime_delegation>"
    );
    for text in [
        format!("Example: {wrapper}"),
        format!("{wrapper} trailing text"),
        wrapper.replace("</input>", ""),
        wrapper.replace("</transcript_delta>", ""),
    ] {
        let record = json!({
            "type":"event_msg","payload":{"type":"user_message","message":text}
        });
        let result = message(TabProgram::Codex, &record).unwrap();
        assert_eq!(result.blocks[0].text, text);
    }
    let assistant = json!({
        "type":"event_msg","payload":{"type":"agent_message","message":wrapper}
    });
    assert_eq!(
        message(TabProgram::Codex, &assistant).unwrap().blocks[0].text,
        wrapper
    );
    let claude = json!({"type":"user","message":{"content":wrapper}});
    assert_eq!(
        message(TabProgram::Claude, &claude).unwrap().blocks[0].text,
        wrapper
    );
}

#[test]
fn codex_uses_embedded_bytes_for_a_clipboard_attachment() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = LogReader::default();
    let data = STANDARD.encode(include_bytes!("../../assets/keybred.png"));
    let raw = json!({"type":"response_item","payload":{
        "type":"message","role":"user","content":[
            {"type":"input_text","text":"Provider wrapper"},
            {"type":"input_image","image_url":format!("data:image/png;base64,{data}")}
        ]
    }});
    let visible = json!({"type":"event_msg","payload":{
        "type":"item_completed","item":{"type":"UserMessage","content":[
            {"type":"local_image","path":"/outside-the-project/clipboard.png"},
            {"type":"text","text":"Use this screenshot"}
        ]}
    }});
    writeln!(file, "{raw}").unwrap();
    assert!(
        reader
            .read(file.path(), TabProgram::Codex)
            .unwrap()
            .messages
            .is_empty()
    );
    writeln!(file, "{visible}").unwrap();
    let update = reader.read(file.path(), TabProgram::Codex).unwrap();
    assert_eq!(update.messages.len(), 1);
    let blocks = &update.messages[0].blocks;
    assert_eq!(blocks.len(), 2);
    assert!(
        blocks[0]
            .image_target
            .as_deref()
            .unwrap()
            .starts_with("data:image/png;")
    );
    assert_eq!(blocks[1].text, "Use this screenshot");

    writeln!(file, "{raw}\n{{}}\n{visible}").unwrap();
    let update = reader.read(file.path(), TabProgram::Codex).unwrap();
    assert_eq!(
        update.messages[0].blocks[0].image_target.as_deref(),
        Some("/outside-the-project/clipboard.png")
    );
}

#[test]
fn watcher_retries_a_missing_log_at_two_seconds() {
    let agent = AgentSession {
        program: TabProgram::Shell,
        id: Some(uuid::Uuid::new_v4()),
    };
    let mut watcher = TranscriptReader::default();
    let start = Instant::now();
    for millis in [0, 1999, 2000] {
        let now = start + Duration::from_millis(millis);
        watcher.poll(Some(agent), None, Path::new("."), now);
        assert_eq!(
            watcher.last_lookup,
            Some(if millis == 2000 { now } else { start })
        );
    }
}

#[test]
fn watcher_keeps_messages_bound_to_the_current_session() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("first.jsonl");
    let data = STANDARD.encode(include_bytes!("../../assets/keybred.png"));
    let record = json!({
        "type":"user",
        "message":{"role":"user","id":"message","content":[
            {"type":"text","text":"First session"},
            {"type":"image","source":{"media_type":"image/png","data":data}}
        ]}
    });
    std::fs::write(&path, format!("{record}\n")).unwrap();
    let agent = AgentSession {
        program: TabProgram::Claude,
        id: Some(uuid::Uuid::new_v4()),
    };
    let mut watcher = TranscriptReader {
        agent: Some(agent),
        path: Some(path.clone()),
        ..TranscriptReader::default()
    };
    let update = watcher.poll(Some(agent), None, root.path(), Instant::now());
    assert_eq!(update.status, Status::Following);
    assert_eq!(update.messages[0].blocks[0].text, "First session");
    assert!(update.messages[0].blocks[1].image.is_some());
    assert!(!update.reset);
    assert!(
        watcher
            .poll(Some(agent), None, root.path(), Instant::now())
            .messages
            .is_empty()
    );
    std::fs::remove_file(path).unwrap();
    let update = watcher.poll(Some(agent), None, root.path(), Instant::now());
    assert_eq!(update.status, Status::WaitingForLog);
    assert!(update.reset);
    let update = watcher.poll(None, None, root.path(), Instant::now());
    assert_eq!(update.status, Status::WaitingForSession);
    assert!(update.reset);
}

#[test]
fn watcher_resolves_codex_identity_and_distinguishes_unreadable_logs() {
    let id = uuid::Uuid::new_v4();
    let agent = AgentSession {
        program: TabProgram::Codex,
        id: Some(id),
    };
    let hint =
        CodexReference::from_title(format!("codex | {id}").as_bytes()).unwrap();
    let mut watcher = TranscriptReader {
        agent: Some(agent),
        path: Some(PathBuf::from("invalid\0transcript")),
        ..Default::default()
    };
    let status = watcher
        .poll(
            Some(agent),
            Some((hint, false)),
            Path::new("."),
            Instant::now(),
        )
        .status;
    assert_eq!(status, Status::UnreadableLog);
    let missing = AgentSession {
        program: TabProgram::Shell,
        id: Some(id),
    };
    let update =
        watcher.poll(Some(missing), None, Path::new("."), Instant::now());
    assert!(update.reset);
    assert_eq!(update.status, Status::WaitingForLog);
}

#[test]
fn complete_backlog_spans_multiple_bounded_polls() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let record = json!({"type":"assistant","message":{"content":"Next"}});
    for _ in 0..=MAX_RECORDS_PER_POLL {
        writeln!(file, "{record}").unwrap();
    }
    let mut reader = LogReader::default();
    let first = reader.read(file.path(), TabProgram::Claude).unwrap();
    assert!(first.more);
    assert_eq!(first.messages.len(), MAX_RECORDS_PER_POLL);
    let last = reader.read(file.path(), TabProgram::Claude).unwrap();
    assert!(!last.more);
    assert_eq!(last.messages.len(), 1);
}

#[test]
fn large_or_malformed_records_do_not_hide_later_messages() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = LogReader::default();
    let oversized = usize::try_from(MAX_RECORD).unwrap() + 2;
    file.write_all(&vec![b'x'; oversized]).unwrap();
    let messages = reader
        .read(file.path(), TabProgram::Claude)
        .unwrap()
        .messages;
    assert!(messages.is_empty());
    let record = json!({"type":"assistant","message":{"content":"Next"}});
    writeln!(file, "\nnot-json\n{record}").unwrap();
    let messages = reader
        .read(file.path(), TabProgram::Claude)
        .unwrap()
        .messages;
    assert_eq!(messages[0].blocks[0].text, "Next");
}

#[test]
fn markdown_handles_lists_tables_and_inline_code() {
    let blocks = markdown::parse(
        "1. `Code`\n2. ~~Old~~ [new](https://example.test)\n\n| A | B |\n|---|---|\n| one | two |",
    );
    assert_eq!(blocks[0].text, "1. Code");
    assert!(blocks[0].highlights[0].1.code);
    assert_eq!(blocks[1].text, "2. Old new");
    assert!(blocks[1].highlights[0].1.strike);
    assert!(blocks[1].highlights[1].1.link);
    assert_eq!(blocks[1].links, [(7..10, "https://example.test".into())]);
    assert_eq!(blocks[3].text, "one  │  two");
}

#[test]
fn markdown_links_preserve_styled_text_and_reject_non_web_urls() {
    let blocks = markdown::parse(
        "[**Issue** #13](https://example.test/13) [Local](file:///tmp/x)",
    );
    assert_eq!(blocks[0].links, [(0..9, "https://example.test/13".into())]);
    assert_eq!(blocks[0].text, "Issue #13 Local");
}

#[test]
fn markdown_keeps_images_tasks_and_line_breaks_as_readable_blocks() {
    let blocks = markdown::parse(
        "- [x] Done\n\nOn the next  \nline.\n\n![Diagram](example.png)\n\n---",
    );
    assert_eq!(blocks[0].text, "• [x] Done");
    assert_eq!(blocks[1].text, "On the next\nline.");
    assert_eq!(blocks[2].kind, BlockKind::Image);
    assert_eq!(blocks[2].text, "Diagram");
    assert_eq!(blocks[2].image_target.as_deref(), Some("example.png"));
    assert_eq!(blocks[3].text, "―――");
}

#[test]
fn claude_displays_slash_commands_as_literal_user_text() {
    let name = "<command-name>/demo:check</command-name>";
    let label = "<command-message>demo:check</command-message>";
    let args = "<command-args>check **this**\nand `that`</command-args>";
    let literal_tag_args =
        "<command-args>show </command-args> here</command-args>";
    for (content, expected) in [
        (
            json!(format!("{label}\n{name}  {args}")),
            "/demo:check check **this**\nand `that`",
        ),
        (
            json!([{"type":"text","text":format!("{name}{label}{args}")}]),
            "/demo:check check **this**\nand `that`",
        ),
        (json!(format!("{label}{name}")), "/demo:check"),
        (
            json!(format!("{name}{label}<command-args> </command-args>")),
            "/demo:check",
        ),
        (
            json!(format!("{label}{name}{literal_tag_args}")),
            "/demo:check show </command-args> here",
        ),
    ] {
        let record = json!({"type":"user","message":{"content":content}});
        let message = message(TabProgram::Claude, &record).unwrap();
        assert_eq!(message.role, Role::User);
        assert_eq!(message.blocks.len(), 1);
        assert_eq!(message.blocks[0].text, expected);
        assert_eq!(message.blocks[0].highlights, []);
    }
}

#[test]
fn log_reader_keeps_claude_commands_and_later_prompts_in_order() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let command = concat!(
        "<command-message>review</command-message>\n",
        "<command-name>/review</command-name>\n",
        "<command-args>these changes</command-args>"
    );
    for content in [command, "What changed?"] {
        let record = json!({"type":"user","message":{"content":content}});
        writeln!(file, "{record}").unwrap();
    }
    let update = LogReader::default()
        .read(file.path(), TabProgram::Claude)
        .unwrap();
    assert_eq!(update.messages.len(), 2);
    assert_eq!(update.messages[0].blocks[0].text, "/review these changes");
    assert_eq!(update.messages[1].blocks[0].text, "What changed?");
}

#[test]
fn command_decoding_preserves_other_transcript_text() {
    let label = "<command-message>demo</command-message>";
    let name = "<command-name>/demo</command-name>";
    for (role, text) in [
        ("user", name.to_owned()),
        ("user", format!("{label}{name} trailing prose")),
        ("user", format!("{label}<command-name>demo</command-name>")),
        ("user", format!("{label}{name}<command-args>unfinished")),
        ("user", format!("<command-message>one{name}{label}{name}")),
        ("user", format!("{name}<command-message>one{name}{label}")),
        ("assistant", format!("{label}{name}")),
    ] {
        let record = json!({"type":role,"message":{"content":text}});
        let message = message(TabProgram::Claude, &record).unwrap();
        assert_eq!(message.blocks[0].text, text);
    }
    let text = format!("{label}{name}");
    let record = json!({
        "type":"event_msg","payload":{"type":"user_message","message":text}
    });
    let message = message(TabProgram::Codex, &record).unwrap();
    assert_eq!(message.blocks[0].text, text);
}

#[test]
fn claude_reads_tool_results_and_embedded_images_in_order() {
    let sidechain = json!({
        "type":"user","isSidechain":true,"message":{"content":"Child prompt"}
    });
    assert!(message(TabProgram::Claude, &sidechain).is_none());
    let record = json!({
        "type":"user","message":{"id":"fixture","content":[
            {"type":"tool_result","tool_use_id":"tool_1","is_error":true,
             "content":[{"type":"text","text":"Tool output"},
                        {"type":"image","source":{"media_type":"image/png","data":"AA=="}},
                        {"type":"image","source":{"data":"AA=="}}]},
            {"type":"image","source":{"media_type":"image/png","data":"AA=="}},
            {"type":"image","source":{"url":"https://example.test/a.png"}}
        ]}
    });
    let result = message(TabProgram::Claude, &record).unwrap();
    assert_eq!(result.key.as_deref(), Some("fixture"));
    assert_eq!(result.blocks.len(), 3);
    assert!(matches!(
        &result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { id, result })
            if id == "tool_1" && result.failed
                && result.output == "Tool output\n[Image]"
                && result.images.len() == 1
                && result.images[0].image_target.as_deref()
                    == Some("data:image/png;base64,AA==")
    ));
    assert_eq!(
        result.blocks[1].image_target.as_deref(),
        Some("data:image/png;base64,AA==")
    );
    assert_eq!(result.blocks[2].kind, BlockKind::Image);
}

#[test]
fn codex_reads_subagent_calls_and_results() {
    let call = json!({"type":"response_item","payload":{
        "type":"function_call","name":"spawn_agent","call_id":"call_1",
        "arguments":"{\"message\":\"Review the tests\"}"
    }});
    let result = json!({"type":"response_item","payload":{
        "type":"function_call_output","call_id":"call_1",
        "output":"{\"agent_id\":\"reviewer\"}"
    }});
    let call = message(TabProgram::Codex, &call).unwrap();
    assert!(matches!(
        call.blocks[0].activity.as_deref(),
        Some(ToolEvent::Call { id, title, input, .. })
            if id == "call_1" && title == "Launch subagent"
                && input.contains("Review the tests")
    ));
    let result = message(TabProgram::Codex, &result).unwrap();
    assert!(matches!(
        result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { id, result })
            if id == "call_1" && !result.failed
                && result.output.contains("reviewer")
    ));
}

#[test]
fn claude_bash_uses_its_description_and_recorded_duration() {
    let call = json!({"type":"assistant","message":{"content":[{
        "type":"tool_use","id":"bash_1","name":"Bash","input":{
            "command":"printf done","description":"Run quick checks",
            "timeout":600_000
        }
    }]}});
    let result = json!({"type":"user","toolUseResult":{"durationMs":125},
        "message":{"content":[{
            "type":"tool_result","tool_use_id":"bash_1","content":"done"
        }]}
    });
    let call = message(TabProgram::Claude, &call).unwrap();
    assert!(matches!(
        call.blocks[0].activity.as_deref(),
        Some(ToolEvent::Call { title, command, .. })
            if title == "Run command · Run quick checks"
                && command.as_deref() == Some("printf done")
    ));
    let result = message(TabProgram::Claude, &result).unwrap();
    assert!(matches!(
        result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if result.wall_time == Some(0.125) && result.output == "done"
    ));
}

#[test]
fn claude_edit_keeps_recorded_hunks() {
    let result = json!({
        "type":"user",
        "toolUseResult":{"structuredPatch":[
            {"lines":[" context","-old","+new"]},
            {"lines":["+added elsewhere"]}
        ]},
        "message":{"content":[{
            "type":"tool_result","tool_use_id":"edit_1",
            "content":[{"type":"text","text":"File updated."}]
        }]}
    });
    let result = message(TabProgram::Claude, &result).unwrap();
    assert!(matches!(
        result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if result.edit_patch.as_deref()
                == Some(" context\n-old\n+new\n…\n+added elsewhere")
    ));
}

#[test]
fn claude_follows_text_and_trackable_calls_in_content_order() {
    let record = json!({"type":"assistant","message":{"content":[
        {"type":"text","text":"Checking"},
        {"type":"tool_use","id":"agent_1","name":"Agent",
         "input":{"prompt":"Review the diff"}},
        {"type":"text","text":"Continuing"}
    ]}});
    let message = message(TabProgram::Claude, &record).unwrap();
    assert_eq!(message.blocks[0].text, "Checking");
    assert!(matches!(
        message.blocks[1].activity.as_deref(),
        Some(ToolEvent::Call { id, title, input, .. })
            if id == "agent_1" && title == "Launch subagent"
                && input.contains("Review the diff")
    ));
    assert_eq!(message.blocks[2].text, "Continuing");
}

#[test]
fn codex_custom_tools_keep_bounded_plain_text_previews() {
    let record = json!({"type":"response_item","payload":{
        "type":"custom_tool_call","call_id":"patch_1","name":"apply_patch",
        "input":format!("\u{001b}{}", "é".repeat(8192))
    }});
    let call = message(TabProgram::Codex, &record).unwrap();
    assert!(matches!(
        call.blocks[0].activity.as_deref(),
        Some(ToolEvent::Call { title, input, .. }) if title == "apply_patch"
            && input.starts_with('é') && input.ends_with("(truncated)")
            && input.len() < 8300
    ));

    let record = json!({"type":"response_item","payload":{
        "type":"custom_tool_call_output","call_id":"patch_1",
        "output":{"exit_code":1,"message":"Failed"}
    }});
    let result = message(TabProgram::Codex, &record).unwrap();
    assert!(matches!(
        result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if result.failed && result.output.contains("Failed")
    ));
}

#[test]
fn codex_tool_output_keeps_text_without_embedding_image_data() {
    let data = STANDARD.encode(include_bytes!("../../assets/keybred.png"));
    let result = json!({"type":"response_item","payload":{
        "type":"custom_tool_call_output","call_id":"call_2","output":[
            {"type":"input_text","text":"Command output"},
            {"type":"input_image","image_url":format!("data:image/png;base64,{data}")}
        ]
    }});
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("codex.jsonl");
    std::fs::write(&path, format!("{result}\n")).unwrap();
    let agent = AgentSession {
        program: TabProgram::Codex,
        id: Some(uuid::Uuid::new_v4()),
    };
    let mut reader = TranscriptReader {
        agent: Some(agent),
        path: Some(path),
        ..TranscriptReader::default()
    };
    let update = reader.poll(Some(agent), None, root.path(), Instant::now());
    let Some(ToolEvent::Result { result, .. }) =
        update.messages[0].blocks[0].activity.as_deref()
    else {
        panic!("expected tool result");
    };
    assert_eq!(result.output, "Command output");
    assert_eq!(result.images.len(), 1);
    assert!(result.images[0].image.is_some());
}

#[test]
fn codex_exec_formats_command_and_unwraps_shell_output() {
    let call = json!({"type":"response_item","payload":{
        "type":"custom_tool_call","call_id":"shell_1","name":"exec",
        "input":r#"text(await tools.exec_command({cmd:"cargo check"}))"#
    }});
    let call = message(TabProgram::Codex, &call).unwrap();
    assert!(matches!(
        call.blocks[0].activity.as_deref(),
        Some(ToolEvent::Call { title, command, .. })
            if title == "Run command" && command.as_deref() == Some("cargo check")
    ));

    let shell = json!({"chunk_id":"test","wall_time_seconds":0.2,
        "exit_code":2,"output":"check failed\n"});
    let result = json!({"type":"response_item","payload":{
        "type":"custom_tool_call_output","call_id":"shell_1",
        "output":[{"type":"input_text",
            "text":format!("Script completed\nWall time: 0.3 seconds\nOutput:\n\n{shell}")}]
    }});
    let result = message(TabProgram::Codex, &result).unwrap();
    assert!(matches!(
        result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if result.failed && result.output == "check failed\n"
                && result.status.as_deref() == Some("Failed · exit 2")
                && result.wall_time == Some(0.3)
    ));
}

#[test]
fn codex_write_stdin_uses_terminal_interaction_title() {
    let call = json!({"type":"response_item","payload":{
        "type":"custom_tool_call","call_id":"send","name":"exec",
        "input":r#"text(await tools.write_stdin({session_id:123,chars:"yes\n"}))"#
    }});
    let call = message(TabProgram::Codex, &call).unwrap();
    assert!(matches!(
        call.blocks[0].activity.as_deref(),
        Some(ToolEvent::Call { title, .. }) if title == "Terminal interaction"
    ));
}

#[test]
fn codex_run_command_keeps_an_open_process_running() {
    let response = json!({"type":"response_item","payload":{
        "type":"custom_tool_call_output","call_id":"shell_1",
        "output":[{"type":"input_text","text":concat!(
            "Script completed\nWall time 3.6 seconds\nOutput:\n\n",
            r#"{"chunk_id":"test","wall_time_seconds":1.001,"session_id":42,"original_token_count":0,"exit_code":0,"output":""}"#
        )}]
    }});
    let message = message(TabProgram::Codex, &response).unwrap();
    assert!(matches!(
        message.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if !result.failed && result.output.is_empty()
                && result.status.as_deref() == Some("Running")
                && result.wall_time == Some(3.6)
    ));
}

#[test]
fn codex_terminal_poll_shows_stdout_without_json_wrapper() {
    let call = json!({"type":"response_item","payload":{
        "type":"custom_tool_call","call_id":"poll","name":"exec",
        "input":r#"text(await tools.write_stdin({session_id:123,chars:"",yield_time_ms:1000}))"#
    }});
    let call = message(TabProgram::Codex, &call).unwrap();
    assert!(matches!(
        call.blocks[0].activity.as_deref(),
        Some(ToolEvent::Call { title, .. }) if title == "Terminal interaction"
    ));

    let stdout = "To example.org:project.git\n   old..new  main -> main\n";
    let shell = json!({
        "chunk_id": "test", "exit_code": 0, "wall_time_seconds": 0.00004,
        "original_token_count": 20, "output": stdout,
    });
    let result = json!({"type":"response_item","payload":{
        "type":"custom_tool_call_output","call_id":"poll",
        "output":[
            {"type":"input_text","text":"Script completed\nWall time 0.6 seconds\nOutput:\n"},
            {"type":"input_text","text":shell.to_string()}
        ]
    }});
    let result = message(TabProgram::Codex, &result).unwrap();
    assert!(matches!(
        result.blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if !result.failed && result.output == stdout
                && result.status.as_deref() == Some("Succeeded")
                && result.wall_time == Some(0.6)
    ));
}

#[test]
fn ordinary_codex_tool_results_keep_shell_shaped_json() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("codex.jsonl");
    let output =
        r#"{"chunk_id":"record","output":"text","metadata":"keep this"}"#;
    let call = json!({"type":"response_item","payload":{
        "type":"function_call","call_id":"ordinary","name":"mcp__example__describe","arguments":"{}"
    }});
    let result = json!({"type":"response_item","payload":{
        "type":"function_call_output","call_id":"ordinary","output":output
    }});
    std::fs::write(&path, format!("{call}\n{result}\n")).unwrap();
    let update = LogReader::default().read(&path, TabProgram::Codex).unwrap();
    assert!(matches!(
        update.messages[1].blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { result, .. })
            if result.output == output && result.status.is_none()
    ));
}

#[test]
fn saved_helpers_link_the_two_stop_hook_runs_across_reads() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = LogReader::default();
    let call = |id, input: &str| {
        json!({"type":"response_item","payload":{
            "type":"custom_tool_call","call_id":id,"name":"exec","input":input
        }})
    };
    let output = |id, seconds: f64, text: &str| {
        json!({"type":"response_item","payload":{
            "type":"custom_tool_call_output","call_id":id,"output":[
                {"type":"input_text","text":format!("Script completed\nWall time {seconds} seconds\nOutput:\n")},
                {"type":"input_text","text":text}
            ]
        }})
    };
    let setup = concat!(
        r#"store('run',`async(cmd,opts={})=>tools.exec_command({cmd,login:false,...opts})`)"#,
        "\n",
        r#"store('esc',`async(cmd,justification,extra={})=>{let r=await eval(load('run'))(cmd,{sandbox_permissions:'require_escalated',justification,...extra});text(r.session_id??r.output);if(r.exit_code)text(r.exit_code)}`)"#,
        "\n",
        r#"store("poll",`async(id,wait=10000)=>text(await tools.write_stdin({session_id:id,chars:'',yield_time_ms:wait,max_output_tokens:500}))`)"#
    );
    let launch = concat!(
        r#"store("hook",`async()=>eval(load("esc"))("time bash -c 'root=\\"$(git rev-parse --show-toplevel)\\" && bash \\"$root/scripts/check-rustbase-pin.sh\\" && bash \\"$root/.rustbase/scripts/codex-stop-check.sh\\"' <<< '{}'","Rerun the exact Stop hook",{yield_time_ms:500,max_output_tokens:500})`)"#,
        "\nawait eval(load('hook'))()"
    );
    writeln!(
        file,
        "{}\n{}",
        call("setup", setup),
        output("setup", 0.1, "")
    )
    .unwrap();
    reader.read(file.path(), TabProgram::Codex).unwrap();
    for (id, input, session, elapsed) in [
        ("first", launch, 33401, 3.3),
        ("second", "await eval(load('hook'))()", 94294, 3.1),
    ] {
        writeln!(
            file,
            "{}\n{}",
            call(id, input),
            output(id, elapsed, &session.to_string())
        )
        .unwrap();
        let update = reader.read(file.path(), TabProgram::Codex).unwrap();
        assert_eq!(update.messages.len(), 2);
        assert!(matches!(update.messages[0].blocks[0].activity.as_deref(),
            Some(ToolEvent::Call {kind:ToolKind::Command,command:Some(cmd),..})
                if cmd.contains("bash \"$root/.rustbase/scripts/codex-stop-check.sh\"")));
        assert!(matches!(update.messages[1].blocks[0].activity.as_deref(),
            Some(ToolEvent::Result {result,..}) if result.output == session.to_string()));
        if session == 33401 {
            let pending =
                json!({"chunk_id":"b503c7","session_id":33401,"output":""});
            writeln!(
                file,
                "{}\n{}",
                call("pending", "await eval(load('poll'))(33401,20000)"),
                output("pending", 20., &pending.to_string())
            )
            .unwrap();
        }
        let (wait, seconds, stdout) = if session == 33401 {
            (
                30000,
                28.3,
                "{}\n\nreal\t1m7.115s\nuser\t3m24.608s\nsys\t0m14.893s\n",
            )
        } else {
            (
                20000,
                19.6,
                "{}\n\nreal\t0m22.502s\nuser\t0m17.057s\nsys\t0m5.949s\n",
            )
        };
        let poll = format!("await eval(load('poll'))({session},{wait})");
        let shell = json!({"chunk_id":"a9791c","exit_code":0,"output":stdout});
        writeln!(
            file,
            "{}\n{}",
            call("finish", &poll),
            output("finish", seconds, &shell.to_string())
        )
        .unwrap();
        let update = reader.read(file.path(), TabProgram::Codex).unwrap();
        assert_eq!(update.messages.len(), if session == 33401 { 2 } else { 1 });
        for message in &update.messages {
            assert!(matches!(message.blocks[0].activity.as_deref(),
                Some(ToolEvent::Result {id:target,result}) if target == id && result.followup == Some(TerminalFollowup::Poll)));
        }
    }
}

#[test]
fn terminal_checks_stay_with_the_command_across_log_reads() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("codex.jsonl");
    let event = |payload| json!({"type":"response_item","payload":payload});
    let call = |id, input| {
        event(
            json!({"type":"custom_tool_call","call_id":id,"name":"exec","input":input}),
        )
    };
    let result = |id, shell: Value| {
        event(json!({
            "type":"custom_tool_call_output","call_id":id,
            "output":format!("Script completed\nWall time: 0.3 seconds\nOutput:\n{shell}")
        }))
    };
    let start = call(
        "start",
        r#"text(await tools.exec_command({cmd:"cargo check"}))"#,
    );
    let running = json!({"chunk_id":"first","session_id":123,"output":""});
    let initial_result = result("start", running.clone());
    std::fs::write(&path, format!("{start}\n{initial_result}\n")).unwrap();
    let mut reader = LogReader::default();
    let initial = reader.read(&path, TabProgram::Codex).unwrap();
    assert_eq!(initial.messages.len(), 2);

    let check = call(
        "check",
        r#"text(await tools.write_stdin({session_id:123,chars:""}))"#,
    );
    let empty_result = result("check", running);
    let finish = call(
        "finish",
        r#"text(await tools.write_stdin({session_id:123,chars:"yes\n"}))"#,
    );
    let output = result(
        "finish",
        json!({"chunk_id":"last","exit_code":0,"output":"done\n"}),
    );
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(file, "{check}\n{empty_result}\n{finish}\n{output}").unwrap();
    let updated = reader.read(&path, TabProgram::Codex).unwrap();
    assert_eq!(updated.messages.len(), 1);
    assert!(matches!(
        updated.messages[0].blocks[0].activity.as_deref(),
        Some(ToolEvent::Result { id, result })
            if id == "start" && result.output == "done\n"
    ));
}

#[test]
fn uses_recorded_timestamps_for_messages_and_activity() {
    let codex = json!({
        "timestamp": "2026-12-15T10:20:30.123Z",
        "type": "response_item",
        "payload": {"type": "function_call", "name": "exec_command",
                    "call_id": "test", "arguments": "{}"}
    });
    let claude = json!({
        "type": "user", "message": {"role": "user", "content": "hello",
                                   "timestamp": "2026-12-15T11:20:30.123+01:00"}
    });
    let codex = message(TabProgram::Codex, &codex).unwrap();
    let claude = message(TabProgram::Claude, &claude).unwrap();
    assert_eq!(
        codex.timestamp,
        Some("2026-12-15T10:20:30.123Z".parse().unwrap())
    );
    assert_eq!(claude.timestamp, codex.timestamp);
}
