//! Tool calls and their results from the local session log.

use serde_json::Value;

mod execution;

const PREVIEW_BYTES: usize = 8 * 1024;
const PREVIEW_LINES: usize = 80;

pub(crate) enum ToolEvent {
    Call {
        id: String,
        title: String,
        input: String,
        command: Option<String>,
    },
    Result {
        id: String,
        result: ToolResult,
    },
}

pub(crate) struct ToolResult {
    pub(crate) output: String,
    pub(crate) failed: bool,
    pub(crate) status: Option<String>,
    pub(crate) wall_time: Option<f64>,
    pub(crate) raw_json: Option<String>,
}

impl ToolEvent {
    pub(super) fn claude(item: &Value) -> Option<Self> {
        match item["type"].as_str()? {
            "tool_use" => call(&item["id"], &item["name"], &item["input"]),
            "tool_result" => result(
                &item["tool_use_id"],
                &item["content"],
                item["is_error"] == true,
                false,
            ),
            _ => None,
        }
    }

    pub(super) fn codex(item: &Value) -> Option<Self> {
        match item["type"].as_str()? {
            "function_call" => {
                call(&item["call_id"], &item["name"], &item["arguments"])
            }
            "custom_tool_call" => {
                call(&item["call_id"], &item["name"], &item["input"])
            }
            "function_call_output" | "custom_tool_call_output" => {
                let output = &item["output"];
                let failed = item["is_error"] == true
                    || output["is_error"] == true
                    || output["exit_code"]
                        .as_i64()
                        .is_some_and(|code| code != 0);
                result(
                    &item["call_id"],
                    output,
                    failed,
                    item["type"] == "custom_tool_call_output",
                )
            }
            _ => None,
        }
    }
}

fn call(id: &Value, name: &Value, input: &Value) -> Option<ToolEvent> {
    let name = name.as_str()?;
    let command = execution::command(name, input)
        .filter(|command| !command.trim().is_empty())
        .map(|command| preview(&command, PREVIEW_BYTES));
    let title = match name {
        _ if execution::is_terminal_interaction(name, input) => {
            "Terminal interaction"
        }
        _ if command.is_some() => "Run command",
        "exec" => "Run tools",
        "Agent" | "Task" | "spawn_agent" => "Launch subagent",
        "wait_agent" => "Wait for subagent",
        "send_input" => "Send input to subagent",
        "close_agent" => "Close subagent",
        "resume_agent" => "Resume subagent",
        name => name,
    };
    Some(ToolEvent::Call {
        id: id.as_str()?.to_owned(),
        title: preview(title.lines().next().unwrap_or(title), 120),
        input: preview(&value_text(input), PREVIEW_BYTES),
        command,
    })
}

fn result(
    id: &Value,
    value: &Value,
    failed: bool,
    decode_execution: bool,
) -> Option<ToolEvent> {
    let text = if let Some(items) = value.as_array() {
        items
            .iter()
            .map(result_block)
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        value_text(value)
    };
    let execution =
        decode_execution.then(|| execution::output(&text)).flatten();
    let (text, status, failed, wall_time, raw_json) =
        execution.map_or((text, None, failed, None, None), |execution| {
            let status = if failed && !execution.failed {
                None
            } else {
                execution.status
            };
            (
                execution.text,
                status,
                failed || execution.failed,
                execution.wall_time,
                execution.raw_json,
            )
        });
    Some(ToolEvent::Result {
        id: id.as_str()?.to_owned(),
        result: ToolResult {
            output: preview(&text, PREVIEW_BYTES),
            failed,
            status,
            wall_time,
            raw_json: raw_json.map(|json| preview(&json, PREVIEW_BYTES)),
        },
    })
}

fn result_block(item: &Value) -> String {
    match item["type"].as_str() {
        Some("text" | "input_text" | "output_text") => {
            value_text(&item["text"])
        }
        Some("image" | "input_image" | "output_image") => "[Image]".into(),
        _ => value_text(item),
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

fn preview(text: &str, bytes: usize) -> String {
    let end = text
        .match_indices('\n')
        .nth(PREVIEW_LINES - 1)
        .map_or(text.len(), |(end, _)| end)
        .min(text.floor_char_boundary(bytes));
    let mut preview: String = text[..end]
        .chars()
        .filter(|&ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    if end < text.len() {
        preview.push_str("\n… (truncated)");
    }
    preview
}
