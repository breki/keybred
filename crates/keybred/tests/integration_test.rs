use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn unknown_options_fail_without_opening_a_window() {
    Command::cargo_bin("keybred")
        .unwrap()
        .arg("--unknown-keybred-option")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unexpected argument"));
}

#[test]
fn cli_version_flag() {
    Command::cargo_bin("keybred")
        .unwrap()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("keybred"));
}

#[test]
fn cli_help_flag() {
    Command::cargo_bin("keybred")
        .unwrap()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn cli_agent_hook_records_only_a_valid_session_id() {
    let directory = tempfile::tempdir().unwrap();
    let event = r#"{"hook_event_name":"SessionStart","session_id":"bad-id"}"#;
    Command::cargo_bin("keybred")
        .unwrap()
        .env("KEYBRED_AGENT_STATE_DIR", directory.path())
        .arg("--record-agent-session")
        .write_stdin(event)
        .assert()
        .failure();
    let state = directory.path().join("session-id");
    assert!(!state.exists());

    let id = uuid::Uuid::from_u128(42).to_string();
    Command::cargo_bin("keybred")
        .unwrap()
        .env("KEYBRED_AGENT_STATE_DIR", directory.path())
        .arg("--record-agent-session")
        .write_stdin(
            serde_json::json!({
                "hook_event_name": "SessionStart",
                "session_id": id,
                "transcript_path": "/agent/private-history"
            })
            .to_string(),
        )
        .assert()
        .success()
        .stdout("");
    assert_eq!(std::fs::read_to_string(state).unwrap(), id);
}
