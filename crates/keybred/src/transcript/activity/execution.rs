//! Presentation of recorded shell execution.

use serde_json::Value;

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

fn script_command(script: &str) -> Option<String> {
    let script = script.trim_start();
    let script = if script.starts_with("// @exec:") {
        script.split_once('\n')?.1.trim_start()
    } else {
        script
    };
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
}

pub(super) fn output(text: &str) -> Option<Output> {
    let (heading, rest) = text.split_once('\n')?;
    let running = heading.starts_with("Script running with cell ID ");
    if !running && heading != "Script completed" {
        return None;
    }
    let (elapsed, rest) = rest.strip_prefix("Wall time: ")?.split_once('\n')?;
    let body = rest
        .strip_prefix("Output:")?
        .strip_prefix('\n')?
        .trim_start_matches('\n');
    let value = serde_json::from_str::<Value>(body).ok();
    if let Some(shell) = value.as_ref()
        && shell["chunk_id"].is_string()
        && let Some(output) = shell["output"].as_str()
    {
        let exit = shell["exit_code"].as_i64();
        let duration = shell["wall_time_seconds"].as_f64();
        let status = match (exit, duration) {
            (Some(code), Some(seconds)) => {
                Some(format!("Exit {code} · {seconds}s"))
            }
            (Some(code), None) => Some(format!("Exit {code}")),
            _ if shell["session_id"].is_number() => Some("Running".into()),
            _ => None,
        };
        return Some(Output {
            text: output.to_owned(),
            status,
            failed: exit.is_some_and(|code| code != 0),
        });
    }
    let status = if running {
        Some("Running".into())
    } else {
        elapsed
            .strip_suffix(" seconds")
            .and_then(|seconds| seconds.parse::<f64>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.)
            .map(|seconds| format!("Finished · {seconds}s"))
    };
    Some(Output {
        text: body.to_owned(),
        status,
        failed: false,
    })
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
        assert_eq!(completed.status.as_deref(), Some("Finished · 0.3s"));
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
        assert!(
            output("Script completed\ncontent produced by the command")
                .is_none()
        );
    }
}
