use std::time::{Duration, SystemTime, UNIX_EPOCH};

use keybred::session::{Output, Session, SessionError};

#[test]
fn shell_starts_in_the_supplied_directory_and_exits() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory =
        std::env::temp_dir().join(format!("keybred terminal {unique}"));
    std::fs::create_dir(&directory).unwrap();
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        (
            "powershell.exe",
            &["-NoProfile", "-Command", "(Get-Location).Path"],
        )
    } else {
        ("bash", &["--noprofile", "--norc", "-c", "pwd"])
    };
    let (session, output) = Session::start(program, args, &directory).unwrap();
    assert!(matches!(
        session.write(&vec![0; 1024 * 1024 + 1]),
        Err(SessionError::InputTooLarge)
    ));
    let mut bytes = Vec::new();
    loop {
        match output.recv_timeout(Duration::from_secs(10)).unwrap() {
            Output::Bytes(chunk) => bytes.extend(chunk),
            Output::Closed => break,
            Output::Error(error) => panic!("PTY read failed: {error}"),
        }
    }
    drop(session);
    std::fs::remove_dir(&directory).unwrap();
    assert!(
        String::from_utf8_lossy(&bytes)
            .contains(&directory.to_string_lossy().to_string()),
        "unexpected shell output: {bytes:?}"
    );
}

#[cfg(unix)]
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
