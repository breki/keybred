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
