#![cfg(unix)]

use std::time::Duration;

use keybred::session::{Output, Session};

#[test]
fn interactive_shell_observes_pty_resizes_and_keyboard_input() {
    let (session, output) = Session::start(
        "bash",
        &["--noprofile", "--norc", "-i"],
        &std::env::temp_dir(),
    )
    .unwrap();
    session.resize(99, 33).unwrap();
    session.write(b"stty size; exit\r").unwrap();
    let mut bytes = Vec::new();
    loop {
        match output.recv_timeout(Duration::from_secs(10)).unwrap() {
            Output::Bytes(chunk) => bytes.extend(chunk),
            Output::Closed => break,
            Output::Error(error) => panic!("PTY read failed: {error}"),
        }
    }
    assert!(String::from_utf8_lossy(&bytes).contains("33 99"));
}
