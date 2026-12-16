//! Presentation of recorded shell execution.

use std::fmt::Write as _;

use serde_json::Value;

use super::RUNNING_STATUS;

pub(super) fn command(name: &str, input: &Value) -> Option<String> {
    let field = match name {
        "Bash" => "command",
        "exec_command" => "cmd",
        "exec" => return script_command(input.as_str()?),
        _ => return None,
    };
    if let Some(text) = input.as_str() {
        let args: Value = serde_json::from_str(text).ok()?;
        return args[field].as_str().map(str::to_owned);
    }
    input[field].as_str().map(str::to_owned)
}

pub(super) fn is_terminal_interaction(name: &str, input: &Value) -> bool {
    name == "write_stdin"
        || name == "exec"
            && input.as_str().and_then(script_body).is_some_and(|script| {
                script.starts_with("text(await tools.write_stdin(")
                    || script.starts_with("text((await tools.write_stdin(")
            })
}

fn script_body(script: &str) -> Option<&str> {
    let script = script.trim_start();
    if script.starts_with("// @exec:") {
        Some(script.split_once('\n')?.1.trim_start())
    } else {
        Some(script)
    }
}

fn script_command(script: &str) -> Option<String> {
    let script = script_body(script)?;
    let args = [
        "text(await tools.exec_command(",
        "text((await tools.exec_command(",
    ]
    .into_iter()
    .find_map(|prefix| script.strip_prefix(prefix))?;
    let (key, value) = args.trim_start().strip_prefix('{')?.split_once(':')?;
    if key.trim() != "cmd" {
        return None;
    }
    let value = value.trim_start();
    if value.starts_with('"') {
        let mut strings =
            serde_json::Deserializer::from_str(value).into_iter::<String>();
        let command = strings.next()?.ok()?;
        return matches!(
            value[strings.byte_offset()..].trim_start().chars().next(),
            Some(',' | '}')
        )
        .then_some(command);
    }
    let (command, rest) = value.strip_prefix('`')?.split_once('`')?;
    (!command.contains('\\')
        && !command.contains("${")
        && matches!(rest.trim_start().chars().next(), Some(',' | '}')))
    .then(|| command.to_owned())
}

pub(super) struct Output {
    pub(super) text: String,
    pub(super) status: Option<String>,
    pub(super) failed: bool,
    pub(super) wall_time: Option<f64>,
    pub(super) raw_json: Option<String>,
}

pub(super) fn output(text: &str) -> Option<Output> {
    let (heading, rest) = text.split_once('\n')?;
    let running = heading.starts_with("Script running with cell ID ");
    if !running && heading != "Script completed" {
        return None;
    }
    let (timing, rest) = rest.split_once('\n')?;
    let elapsed = timing
        .strip_prefix("Wall time: ")
        .or_else(|| timing.strip_prefix("Wall time "))?;
    let body = rest.strip_prefix("Output:\n")?.trim_start_matches('\n');
    let mut output = Output {
        text: String::new(),
        status: None,
        failed: false,
        wall_time: elapsed
            .strip_suffix(" seconds")
            .and_then(|seconds| seconds.parse::<f64>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.),
        raw_json: None,
    };
    let mut formatted = String::new();
    if let Some(value) = structured(body) {
        output.raw_json = Some(body.to_owned());
        readable(&value, &mut output, &mut formatted, false);
    } else {
        for line in body.split_inclusive('\n') {
            if let Some(value) = structured(line) {
                if output.raw_json.is_none() {
                    output.raw_json = Some(body.to_owned());
                }
                let start = formatted.len();
                readable(&value, &mut output, &mut formatted, true);
                if line.ends_with('\n') && !formatted[start..].ends_with('\n') {
                    formatted.push('\n');
                }
            } else {
                formatted.push_str(line);
            }
        }
    }
    if running && !output.failed {
        output.status = Some(RUNNING_STATUS.into());
    }
    output.text = formatted;
    Some(output)
}

fn structured(text: &str) -> Option<Value> {
    let value = serde_json::from_str::<Value>(text).ok()?;
    (value.is_array() || value.is_object()).then_some(value)
}

fn readable(
    value: &Value,
    output: &mut Output,
    formatted: &mut String,
    show_caption: bool,
) {
    if let Value::Array(items) = value {
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                formatted.push_str("\n\n");
            }
            read_result(item, output, formatted, true);
        }
    } else {
        read_result(value, output, formatted, show_caption);
    }
}

fn read_result(
    value: &Value,
    output: &mut Output,
    formatted: &mut String,
    show_caption: bool,
) {
    // Unwrap a fulfilled result only when it contains a shell record.
    // Other status fields belong to the displayed data.
    if let Some(inner) = value
        .as_object()
        .filter(|fields| fields.len() == 2 && value["status"] == "fulfilled")
        .and_then(|fields| fields.get("value"))
        && read_shell(inner, output, formatted, show_caption)
    {
        return;
    }
    if !read_shell(value, output, formatted, show_caption) {
        read_data(value, formatted);
    }
}

fn read_shell(
    value: &Value,
    output: &mut Output,
    formatted: &mut String,
    show_caption: bool,
) -> bool {
    if value["chunk_id"].is_string()
        && let Some(text) = value["output"].as_str()
    {
        let has_session = value["session_id"].is_number();
        // A live session can report zero before the process has exited.
        let exit = value["exit_code"]
            .as_i64()
            .filter(|&code| code != 0 || !has_session);
        output.wall_time = output.wall_time.or_else(|| {
            value["wall_time_seconds"]
                .as_f64()
                .filter(|seconds| *seconds >= 0.)
        });
        let (status, failed) = match exit {
            Some(0) => ("Succeeded".into(), false),
            Some(code) => (format!("Failed · exit {code}"), true),
            None if has_session => (RUNNING_STATUS.into(), false),
            None => ("Result".into(), false),
        };
        if show_caption {
            if let Some(code) = exit {
                let _ = write!(formatted, "Exit {code}");
            } else {
                formatted.push_str(&status);
            }
            if !text.is_empty() {
                formatted.push('\n');
            }
        }
        if !output.failed {
            output.status = Some(status);
        }
        output.failed |= failed;
        if !text.is_empty() {
            formatted.push_str(text);
        }
        true
    } else {
        false
    }
}

fn read_data(value: &Value, formatted: &mut String) {
    match value {
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    formatted.push_str("\n\n");
                }
                read_data(item, formatted);
            }
        }
        Value::Object(fields) => {
            for (index, (key, value)) in fields.iter().enumerate() {
                if index > 0 {
                    formatted.push('\n');
                }
                formatted.push_str(key);
                formatted.push_str(": ");
                read_data(value, formatted);
            }
        }
        Value::String(text) => formatted.push_str(text),
        value => {
            let _ = write!(formatted, "{value}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_literal_commands_without_interpreting_tool_scripts() {
        assert_eq!(
            command("Bash", &json!({"command":"cargo check"})).as_deref(),
            Some("cargo check")
        );
        assert_eq!(
            command("exec_command", &json!(r#"{"cmd":"cargo fmt"}"#))
                .as_deref(),
            Some("cargo fmt")
        );
        assert_eq!(
            script_command(concat!(
                "// @exec: {}\n",
                "text((await tools.exec_command({ cmd: `git status\nls` })).output)"
            )),
            Some("git status\nls".into())
        );
        for script in [
            "text(await tools.exec_command({cmd:`echo ${value}`}))",
            r#"text(await tools.exec_command({cmd:"echo " + value}))"#,
            "text(await tools.exec_command({workdir: path, cmd: command}))",
            "text(await tools.web__run({}))",
        ] {
            assert!(script_command(script).is_none());
        }
    }

    #[test]
    fn preserves_plain_exec_output_and_running_status() {
        let completed = output(
            "Script completed\nWall time: 0.3 seconds\nOutput:\n\nhello\n",
        )
        .unwrap();
        assert_eq!(completed.text, "hello\n");
        assert_eq!(completed.status, None);
        assert_eq!(completed.wall_time, Some(0.3));
        assert!(completed.raw_json.is_none());
        let pending = output(
            "Script running with cell ID abc\nWall time: 1 seconds\nOutput:\n",
        )
        .unwrap();
        assert_eq!(pending.status.as_deref(), Some("Running"));
        let shell = output(concat!(
            "Script completed\nWall time: 1 seconds\nOutput:\n",
            r#"{"chunk_id":"test","session_id":1,"output":"waiting"}"#
        ))
        .unwrap();
        assert_eq!(shell.status.as_deref(), Some("Running"));
        assert_eq!(shell.text, "waiting");
        assert!(shell.raw_json.is_some());
        assert!(
            output("Script completed\ncontent produced by the command")
                .is_none()
        );
    }
    #[test]
    fn formats_multiple_tool_results_and_retains_raw_json() {
        let body = concat!(
            r#"[{"status":"fulfilled","value":{"chunk_id":"test","exit_code":0,"output":"hello"}},{"status":"rejected","reason":{"error":"permission denied"}}]"#,
            "\n",
            r#"{"count":3}"#,
            "\nplain output\n"
        );
        let result = output(&format!(
            "Script completed\nWall time: 0.2 seconds\nOutput:\n{body}"
        ))
        .unwrap();
        assert_eq!(result.raw_json.as_deref(), Some(body));
        assert_eq!(result.wall_time, Some(0.2));
        assert!(!result.failed);
        assert!(result.text.contains("Exit 0\nhello"));
        assert!(result.text.contains("reason: error: permission denied"));
        assert!(result.text.contains("status: rejected"));
        assert!(result.text.contains("count: 3\nplain output"));
    }

    #[test]
    fn keeps_status_and_fields_of_ordinary_json_output() {
        let body = concat!(
            r#"{"data":{"error":"expected","exit_code":42},"status":"fulfilled","value":1}"#,
            "\n",
            r#"{"items":[{"chunk_id":"data","exit_code":2,"output":"example"}]}"#,
        );
        let result = output(&format!(
            "Script completed\nWall time: 0.1 seconds\nOutput:\n{body}"
        ))
        .unwrap();
        assert!(!result.failed);
        assert!(result.status.is_none());
        assert!(result.text.contains("error: expected"));
        assert!(result.text.contains("status: fulfilled"));
        assert!(result.text.contains("chunk_id: data"));
    }

    #[test]
    fn keeps_rejection_data_without_marking_the_script_failed() {
        let data = r#"{"status":"rejected","reason":"application validation"}"#;
        for body in [data.to_owned(), format!("[{data}]")] {
            let result = output(&format!(
                "Script completed\nWall time: 0.1 seconds\nOutput:\n{body}"
            ))
            .unwrap();
            assert!(!result.failed);
            assert!(result.text.contains("status: rejected"));
            assert!(result.text.contains("reason: application validation"));
        }
    }
}
