//! Tool calls and their results from the local session log.

use serde_json::Value;

use super::{Block, image_block};

mod edit;
mod execution;

const PREVIEW_BYTES: usize = 8 * 1024;
const PREVIEW_LINES: usize = 80;
const RUNNING_STATUS: &str = "Running";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ToolKind {
    #[default]
    Other,
    Command,
    Batch,
    TerminalInteraction,
    Edit,
}

pub(crate) enum ToolEvent {
    Call {
        id: String,
        title: String,
        kind: ToolKind,
        input: String,
        command: Option<String>,
        claude: Option<ClaudeCall>,
    },
    Result {
        id: String,
        result: ToolResult,
    },
}

pub(crate) enum ClaudeCall {
    Bash,
    Edit { file: String, changes: String },
}

pub(crate) struct ToolResult {
    pub(crate) output: String,
    pub(crate) images: Vec<Block>,
    pub(crate) failed: bool,
    pub(crate) status: Option<String>,
    pub(crate) wall_time: Option<f64>,
    pub(crate) edit_patch: Option<String>,
}

impl ToolResult {
    pub(crate) fn is_running(&self) -> bool {
        self.status.as_deref() == Some(RUNNING_STATUS)
    }
}

impl ToolEvent {
    pub(super) fn claude(item: &Value, metadata: &Value) -> Option<Self> {
        match item["type"].as_str()? {
            "tool_use" => {
                let input = &item["input"];
                let claude = match item["name"].as_str()? {
                    "Bash" if input["command"].is_string() => {
                        Some(ClaudeCall::Bash)
                    }
                    "Edit" => edit::call(input),
                    _ => None,
                };
                call(&item["id"], &item["name"], input, claude)
            }
            "tool_result" => {
                let value = &item["content"];
                let interrupted = metadata["interrupted"] == true;
                let id = item["tool_use_id"].as_str()?.to_owned();
                let mut result = result(
                    value,
                    item["is_error"] == true || interrupted,
                    false,
                );
                result.wall_time = metadata["durationMs"]
                    .as_f64()
                    .filter(|ms| *ms >= 0. && ms.is_finite())
                    .map(|ms| ms / 1_000.);
                result.edit_patch = edit::recorded_patch(metadata);
                if interrupted {
                    result.status = Some("Interrupted".into());
                }
                Some(Self::Result { id, result })
            }
            _ => None,
        }
    }

    pub(super) fn codex(item: &Value) -> Option<Self> {
        match item["type"].as_str()? {
            "function_call" => {
                call(&item["call_id"], &item["name"], &item["arguments"], None)
            }
            "custom_tool_call" => {
                call(&item["call_id"], &item["name"], &item["input"], None)
            }
            "function_call_output" | "custom_tool_call_output" => {
                let output = &item["output"];
                let failed = item["is_error"] == true
                    || output["is_error"] == true
                    || output["exit_code"]
                        .as_i64()
                        .is_some_and(|code| code != 0);
                Some(Self::Result {
                    id: item["call_id"].as_str()?.to_owned(),
                    result: result(
                        output,
                        failed,
                        item["type"] == "custom_tool_call_output",
                    ),
                })
            }
            _ => None,
        }
    }
}

fn call(
    id: &Value,
    name: &Value,
    input: &Value,
    claude: Option<ClaudeCall>,
) -> Option<ToolEvent> {
    let name = name.as_str()?;
    let command = execution::command(name, input)
        .filter(|command| !command.trim().is_empty())
        .map(|command| preview(&command, PREVIEW_BYTES));
    let (kind, title) = if execution::is_terminal_interaction(name, input) {
        (ToolKind::TerminalInteraction, "Terminal interaction")
    } else if command.is_some() {
        (ToolKind::Command, "Run command")
    } else if name == "exec" {
        (ToolKind::Batch, "Run tools")
    } else if matches!(claude, Some(ClaudeCall::Edit { .. })) {
        (ToolKind::Edit, name)
    } else {
        (ToolKind::Other, name)
    };
    let title = match title {
        "Agent" | "Task" | "spawn_agent" => "Launch subagent",
        "wait_agent" => "Wait for subagent",
        "send_input" => "Send input to subagent",
        "close_agent" => "Close subagent",
        "resume_agent" => "Resume subagent",
        name => name,
    };
    let title = match (&claude, input["description"].as_str()) {
        (Some(ClaudeCall::Bash), Some(description))
            if !description.trim().is_empty() =>
        {
            format!("{title} · {}", description.trim())
        }
        _ => title.to_owned(),
    };
    Some(ToolEvent::Call {
        id: id.as_str()?.to_owned(),
        title: preview(title.lines().next().unwrap_or(&title), 120),
        kind,
        input: preview(&value_text(input), PREVIEW_BYTES),
        command,
        claude,
    })
}

fn result(value: &Value, failed: bool, decode_execution: bool) -> ToolResult {
    let mut images = Vec::new();
    let text = if let Some(items) = value.as_array() {
        items
            .iter()
            .filter_map(|item| {
                if let Some(image) = image_block(item) {
                    images.push(image);
                    None
                } else {
                    Some(result_block(item))
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else if let Some(image) = image_block(value) {
        images.push(image);
        String::new()
    } else {
        value_text(value)
    };
    let execution =
        decode_execution.then(|| execution::output(&text)).flatten();
    let (text, status, failed, wall_time) =
        execution.map_or((text, None, failed, None), |execution| {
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
            )
        });
    ToolResult {
        output: preview(&text, PREVIEW_BYTES),
        images,
        failed,
        status,
        wall_time,
        edit_patch: None,
    }
}

fn result_block(item: &Value) -> String {
    match item["type"].as_str() {
        Some("text" | "input_text" | "output_text") => {
            value_text(&item["text"])
        }
        Some(
            "image" | "input_image" | "output_image" | "local_image"
            | "localImage",
        ) => "[Image]".into(),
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
