//! Readable previews of Claude Code replacements.

use serde_json::Value;

use super::{ClaudeCall, PREVIEW_BYTES, PREVIEW_LINES, preview};

pub(super) fn call(input: &Value) -> Option<ClaudeCall> {
    let file = preview(input["file_path"].as_str()?, PREVIEW_BYTES);
    let before = input["old_string"].as_str()?;
    let after = input["new_string"].as_str()?;
    Some(ClaudeCall::Edit {
        file,
        changes: replacement(before, after),
    })
}

fn replacement(before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let prefix = before
        .lines()
        .zip(after.lines())
        .take_while(|(left, right)| left == right)
        .count();
    let old_len = before.lines().count() - prefix;
    let new_len = after.lines().count() - prefix;
    if old_len == 0 && new_len == 0 {
        return "Line endings changed".into();
    }
    let suffix = before
        .lines()
        .rev()
        .zip(after.lines().rev())
        .take(old_len.min(new_len))
        .take_while(|(left, right)| left == right)
        .count();
    let context = prefix.min(2);
    let lines = before
        .lines()
        .skip(prefix - context)
        .take(context)
        .map(|line| (" ", line))
        .chain(
            before
                .lines()
                .skip(prefix)
                .take(old_len - suffix)
                .map(|line| ("-", line)),
        )
        .chain(
            after
                .lines()
                .skip(prefix)
                .take(new_len - suffix)
                .map(|line| ("+", line)),
        )
        .chain(
            after
                .lines()
                .skip(prefix + new_len - suffix)
                .take(suffix.min(2))
                .map(|line| (" ", line)),
        );
    diff_preview(lines)
}

pub(super) fn recorded_patch(metadata: &Value) -> Option<String> {
    let hunks = metadata["structuredPatch"].as_array()?;
    let lines = hunks
        .iter()
        .filter_map(|hunk| hunk["lines"].as_array())
        .filter(|lines| {
            lines
                .iter()
                .any(|line| line.as_str().is_some_and(|text| !text.is_empty()))
        })
        .enumerate()
        .flat_map(|(index, lines)| {
            (index > 0).then_some(("", "…")).into_iter().chain(
                lines
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|line| ("", line)),
            )
        });
    let patch = diff_preview(lines);
    (!patch.is_empty()).then_some(patch)
}

fn diff_preview<'a>(lines: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut result = String::new();
    for (index, (prefix, line)) in lines.enumerate() {
        if index > 0 {
            result.push('\n');
        }
        result.push_str(prefix);
        result.push_str(&line[..line.ceil_char_boundary(PREVIEW_BYTES + 1)]);
        if result.len() > PREVIEW_BYTES || index >= PREVIEW_LINES - 1 {
            break;
        }
    }
    preview(&result, PREVIEW_BYTES)
}

#[test]
fn replacement_keeps_nearby_context() {
    assert_eq!(
        replacement(
            "earlier\na\nb\nremove\nc\nd\nlater",
            "earlier\na\nb\nc\nd\nlater"
        ),
        " a\n b\n-remove\n c\n d",
    );
}

#[test]
fn replacement_reports_line_ending_only_changes() {
    assert_eq!(replacement("line", "line\n"), "Line endings changed");
    assert_eq!(replacement("line\r\n", "line\n"), "Line endings changed");
    assert_eq!(replacement("line\n", "line\n"), "");
}

#[test]
fn recorded_patch_ignores_empty_hunks() {
    let metadata = serde_json::json!({"structuredPatch": [
        {"lines": []}, {"lines": [null, ""]}
    ]});
    assert_eq!(recorded_patch(&metadata), None);
}

#[test]
fn diff_preview_marks_a_clip_at_a_unicode_boundary() {
    let line = format!("{}é continued", "x".repeat(PREVIEW_BYTES));
    let text = diff_preview(std::iter::once(("", line.as_str())));
    assert!(text.ends_with("\n… (truncated)"));
}
