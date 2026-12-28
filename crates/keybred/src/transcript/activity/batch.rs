//! Read the literal tool calls in a Codex batch without executing its script.

use serde_json::Value;

use super::execution;

#[derive(Default)]
pub(crate) struct Batch {
    pub(crate) calls: Vec<BatchCall>,
    ordered: bool,
}

pub(crate) struct BatchCall {
    pub(crate) name: String,
    pub(crate) summary: Option<String>,
}

#[derive(Default)]
pub(crate) struct BatchResult {
    pub(crate) output: String,
    pub(crate) exit: Option<i64>,
}

impl Batch {
    pub(crate) fn parse(script: &str) -> Self {
        let script = execution::script_body(script).unwrap_or_default();
        let mut batch = Self {
            ordered: true,
            ..Self::default()
        };
        let mut rest = script.trim();
        while !rest.is_empty() {
            let Some((statement, tail)) = statement(rest) else {
                batch.ordered = false;
                break;
            };
            let expression = statement.trim();
            if let Some((name, _)) = expression
                .strip_prefix("text(await tools.")
                .and_then(|call| call.strip_suffix("))"))
                .and_then(|call| call.split_once('('))
                .filter(|(name, _)| {
                    valid_name(name) && tool_names(expression).count() == 1
                })
            {
                let summary = match name {
                    "exec_command" => execution::command(
                        "exec",
                        &Value::String(expression.to_owned()),
                    ),
                    "write_stdin" => execution::terminal_interaction(
                        "exec",
                        &Value::String(expression.to_owned()),
                    )
                    .map(|call| {
                        if call.sent_input {
                            "Send input"
                        } else {
                            "Wait for command output"
                        }
                        .into()
                    }),
                    _ => None,
                };
                batch.calls.push(BatchCall {
                    name: name.into(),
                    summary,
                });
            } else {
                batch.ordered = false;
                batch.calls.extend(tool_names(expression).map(|name| {
                    BatchCall {
                        name: name.into(),
                        summary: None,
                    }
                }));
            }
            rest = tail.trim();
        }
        batch
    }

    pub(crate) fn matches(&self, results: &[BatchResult]) -> bool {
        self.ordered && !results.is_empty() && results.len() == self.calls.len()
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn tool_names(mut script: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        while !script.is_empty() {
            let first = script.chars().next()?;
            if matches!(first, '\'' | '"' | '`') {
                script = quoted(script, first)?;
            } else if let Some(rest) = script.strip_prefix("tools.") {
                let (name, _) = rest.split_once('(')?;
                script = rest;
                if valid_name(name) {
                    return Some(name);
                }
            } else {
                script = &script[first.len_utf8()..];
            }
        }
        None
    })
}

fn statement(script: &str) -> Option<(&str, &str)> {
    let mut rest = script;
    let mut depth = 0usize;
    while let Some(first) = rest.chars().next() {
        match first {
            '\'' | '"' | '`' => {
                rest = quoted(rest, first)?;
                continue;
            }
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth = depth.checked_sub(1)?,
            ';' if depth == 0 => {
                return Some((
                    &script[..script.len() - rest.len()],
                    &rest[1..],
                ));
            }
            _ => {}
        }
        rest = &rest[first.len_utf8()..];
    }
    (depth == 0).then_some((script, ""))
}

pub(super) fn quoted(text: &str, delimiter: char) -> Option<&str> {
    let mut chars = text[1..].char_indices();
    while let Some((offset, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == delimiter {
            return Some(&text[offset + 2..]);
        }
    }
    None
}

#[test]
fn ordered_text_calls_allow_pairing_results() {
    let batch = Batch::parse(
        r#"text(await tools.exec_command({cmd:"echo a; b"})); text(await tools.write_stdin({session_id:1,chars:""}))"#,
    );
    assert_eq!(batch.calls[0].summary.as_deref(), Some("echo a; b"));
    assert_eq!(
        batch.calls[1].summary.as_deref(),
        Some("Wait for command output")
    );
    assert!(batch.matches(&[BatchResult::default(), BatchResult::default()]));
    assert!(!batch.matches(&[BatchResult::default()]));
}

#[test]
fn dynamic_script_lists_names_without_guessing_output_attribution() {
    let batch = Batch::parse(
        r"const value = 'tools.not_a_call()'; const result = await tools.exec_command(args);",
    );
    assert_eq!(batch.calls.len(), 1);
    assert_eq!(batch.calls[0].name, "exec_command");
    assert!(!batch.matches(&[BatchResult::default()]));
}
