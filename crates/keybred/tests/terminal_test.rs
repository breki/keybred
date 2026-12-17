use keybred::terminal::{
    InputAction, Key, TerminalModel, encode_key, grid_dimensions, input_action,
};

#[test]
fn host_shortcuts_preserve_keys_needed_by_terminal_programs() {
    let mut model = TerminalModel::new(80, 24);
    let mut paste = Key::text("v");
    paste.control = true;
    assert_eq!(
        input_action(&paste, &model, 24),
        InputAction::Send(vec![22])
    );
    paste.shift = true;
    assert_eq!(input_action(&paste, &model, 24), InputAction::Paste);
    let mut page = Key::text("pageup");
    page.shift = true;
    assert_eq!(input_action(&page, &model, 24), InputAction::Scroll(24));
    page.name = "pagedown".into();
    assert_eq!(input_action(&page, &model, 24), InputAction::Scroll(-24));
    page.name = "end".into();
    assert_eq!(input_action(&page, &model, 24), InputAction::Bottom);
    page.name = "pageup".into();
    model.feed(b"\x1b[?1049h");
    assert_eq!(
        input_action(&page, &model, 24),
        InputAction::Send(b"\x1b[5;2~".to_vec())
    );
    page.platform = true;
    assert_eq!(input_action(&page, &model, 24), InputAction::Ignore);
}

#[test]
fn shifted_arrows_scroll_one_row_only_on_the_primary_screen() {
    let mut model = TerminalModel::new(80, 24);
    for (name, rows, sequence) in
        [("up", 1, b"\x1b[1;2A"), ("down", -1, b"\x1b[1;2B")]
    {
        let mut key = Key::text(name);
        key.shift = true;
        assert_eq!(input_action(&key, &model, 24), InputAction::Scroll(rows));
        key.control = true;
        assert!(matches!(
            input_action(&key, &model, 24),
            InputAction::Send(_)
        ));
        key.control = false;
        model.feed(b"\x1b[?1049h");
        assert_eq!(
            input_action(&key, &model, 24),
            InputAction::Send(sequence.to_vec()),
        );
        model.feed(b"\x1b[?1049l");
    }
}

#[test]
fn pixel_bounds_produce_nonzero_bounded_grid_dimensions() {
    assert_eq!(grid_dimensions(801.0, 481.0, 10.0, 20.0), (80, 24));
    assert_eq!(grid_dimensions(0.0, -10.0, 10.0, 20.0), (2, 1));
    assert_eq!(grid_dimensions(f32::NAN, 1.0, 0.0, f32::NAN), (2, 1));
    assert_eq!(grid_dimensions(1e20, 1e20, 1.0, 1.0), (u16::MAX, u16::MAX));
}

#[test]
fn paste_obeys_terminal_mode_and_cannot_terminate_its_wrapper() {
    let mut model = TerminalModel::new(10, 4);
    assert_eq!(model.paste("a\r\nb"), b"a\rb");
    model.feed(b"\x1b[?2004h");
    assert_eq!(model.paste("a\x1b[201~b"), b"\x1b[200~a[201~b\x1b[201~");
}

#[test]
fn control_keys_and_unicode_reach_the_shell() {
    let mut key = Key::text("c");
    key.control = true;
    assert_eq!(encode_key(&key, false), Some(vec![3]));
    assert_eq!(
        encode_key(&Key::text("čšž"), false),
        Some("čšž".as_bytes().to_vec())
    );
    assert_eq!(encode_key(&Key::text("enter"), false), Some(vec![13]));
}

#[test]
fn printable_key_names_work_without_a_separate_text_field() {
    let mut key = Key {
        name: "a".into(),
        ..Key::default()
    };
    assert_eq!(encode_key(&key, false), Some(b"a".to_vec()));
    key.shift = true;
    assert_eq!(encode_key(&key, false), Some(b"A".to_vec()));
    key.name = "č".into();
    assert_eq!(encode_key(&key, false), Some("Č".as_bytes().to_vec()));
    key.shift = false;
    assert_eq!(encode_key(&key, false), Some("č".as_bytes().to_vec()));
}

#[test]
fn control_alt_shift_and_unhandled_keys_follow_xterm_encoding() {
    for (name, value) in [
        ("a", 1),
        ("z", 26),
        ("[", 27),
        ("\\", 28),
        ("]", 29),
        ("^", 30),
        ("_", 31),
        ("@", 0),
        ("?", 127),
    ] {
        let mut key = Key::text(name);
        key.control = true;
        assert_eq!(encode_key(&key, false), Some(vec![value]));
    }
    for name in ["1", "multi", "č"] {
        let mut key = Key::text(name);
        key.control = true;
        assert_eq!(encode_key(&key, false), None);
    }
    let mut key = Key::text("a");
    key.alt = true;
    assert_eq!(encode_key(&key, false), Some(b"\x1ba".to_vec()));
    key.platform = true;
    assert_eq!(encode_key(&key, false), None);
    let mut key = Key::text("tab");
    key.shift = true;
    assert_eq!(encode_key(&key, false), Some(b"\x1b[Z".to_vec()));
    key.name = "f1".into();
    assert_eq!(encode_key(&key, false), Some(b"\x1b[1;2P".to_vec()));
    key.name = "pageup".into();
    assert_eq!(encode_key(&key, false), Some(b"\x1b[5;2~".to_vec()));
    let key = Key {
        name: "unknown".into(),
        ..Key::default()
    };
    assert_eq!(encode_key(&key, false), None);
    let mut key = Key::text("backspace");
    key.control = true;
    assert_eq!(encode_key(&key, false), Some(vec![8]));
    key.name = "space".into();
    assert_eq!(encode_key(&key, false), Some(vec![0]));
}

#[test]
fn application_cursor_mode_changes_arrows() {
    let key = Key::text("up");
    assert_eq!(encode_key(&key, false), Some(b"\x1b[A".to_vec()));
    assert_eq!(encode_key(&key, true), Some(b"\x1bOA".to_vec()));
}

#[test]
fn navigation_and_function_keys_have_terminal_sequences() {
    for (name, expected) in [
        ("escape", "\x1b"),
        ("backspace", "\x7f"),
        ("tab", "\t"),
        ("space", " "),
        ("home", "\x1b[H"),
        ("end", "\x1b[F"),
        ("pageup", "\x1b[5~"),
        ("pagedown", "\x1b[6~"),
        ("insert", "\x1b[2~"),
        ("delete", "\x1b[3~"),
        ("f1", "\x1bOP"),
        ("f2", "\x1bOQ"),
        ("f3", "\x1bOR"),
        ("f4", "\x1bOS"),
        ("f5", "\x1b[15~"),
        ("f6", "\x1b[17~"),
        ("f7", "\x1b[18~"),
        ("f8", "\x1b[19~"),
        ("f9", "\x1b[20~"),
        ("f10", "\x1b[21~"),
        ("f11", "\x1b[23~"),
        ("f12", "\x1b[24~"),
    ] {
        assert_eq!(
            encode_key(&Key::text(name), false),
            Some(expected.as_bytes().to_vec()),
            "{name}"
        );
    }
}

#[test]
fn modified_arrows_use_the_terminal_modifier_parameter() {
    let mut key = Key::text("left");
    key.control = true;
    key.shift = true;
    assert_eq!(encode_key(&key, true), Some(b"\x1b[1;6D".to_vec()));
}

#[test]
fn terminal_parses_colors_and_cursor_movement() {
    let mut model = TerminalModel::new(8, 3);
    model.feed(b"a\x1b[31mb\x1b[0m\r\nnext");
    let frame = model.frame();
    assert_eq!(frame.cells[0].text, "a");
    assert_eq!(frame.cells[1].text, "b");
    assert_ne!(frame.cells[0].foreground, frame.cells[1].foreground);
    assert_eq!(frame.cursor, Some((4, 1)));
}

#[test]
fn scrollback_can_be_navigated_and_returned_to_live_output() {
    let mut model = TerminalModel::new(12, 2);
    model.feed(b"first\r\nsecond\r\nthird\r\nfourth");
    model.scroll(2);
    assert_eq!(model.frame().cells[0].text, "f");
    assert_eq!(model.frame().cursor, None);
    model.scroll_to_bottom();
    assert_eq!(model.frame().cells[0].text, "t");
}

#[test]
fn resizing_updates_the_terminal_grid() {
    let mut model = TerminalModel::new(10, 4);
    model.resize(20, 6);
    let frame = model.frame();
    assert_eq!((frame.columns, frame.rows), (20, 6));
    assert_eq!(frame.cells.len(), 120);
}

#[test]
fn unicode_styles_truecolor_and_wide_cells_survive_split_reads() {
    let mut model = TerminalModel::new(16, 3);
    model.feed(b"\x1b[1;3;4;38;2;1;2;3;48;2;4;5;6m");
    let text = "č\u{030c}界".as_bytes();
    model.feed(&text[..1]);
    model.feed(&text[1..]);
    let frame = model.frame();
    assert_eq!(frame.cells[0].text, "č\u{030c}");
    assert_eq!(frame.cells[0].foreground, 0x01_02_03);
    assert_eq!(frame.cells[0].background, 0x04_05_06);
    assert!(
        frame.cells[0].bold
            && frame.cells[0].italic
            && frame.cells[0].underline
    );
    assert_eq!(frame.cells[1].text, "界");
    assert_eq!(frame.cells[2].text, "");
}

#[test]
fn indexed_inverse_hidden_and_dynamic_colors_are_preserved() {
    let mut model = TerminalModel::new(10, 4);
    model.feed(b"\x1b[38;5;196;48;5;240mX\x1b[7mY\x1b[8mZ");
    let frame = model.frame();
    assert_eq!(frame.cells[0].foreground, 0xff_00_00);
    assert_eq!(frame.cells[0].background, 0x58_58_58);
    assert_eq!(frame.cells[1].foreground, 0x58_58_58);
    assert_eq!(frame.cells[1].background, 0xff_00_00);
    assert_eq!(frame.cells[2].text, "");
    model.feed(b"\x1b[0m\x1b]4;1;rgb:11/22/33\x07\x1b[31mQ");
    assert_eq!(model.frame().cells[3].foreground, 0x11_22_33);
}

#[test]
fn size_queries_use_the_measured_cell_dimensions() {
    let mut model = TerminalModel::new(10, 4);
    model.set_cell_pixels(10, 20);
    model.feed(b"\x1b[14t\x1b]10;?\x07");
    let reply = String::from_utf8(model.take_responses()).unwrap();
    assert!(reply.starts_with("\x1b[4;80;100t"));
    assert!(reply.contains("rgb:cdcd/d6d6/f4f4"));
}

#[test]
fn empty_sizes_and_hidden_cursor_are_safe() {
    let mut model = TerminalModel::new(0, 0);
    assert_eq!((model.frame().columns, model.frame().rows), (2, 1));
    model.resize(0, 0);
    model.feed(b"\x1b[?25l\x1b[?1h");
    assert_eq!(model.frame().cursor, None);
    assert!(model.application_cursor());
}

#[test]
fn narrow_terminal_keeps_room_for_wide_characters() {
    let mut model = TerminalModel::new(1, 2);
    model.feed("界".as_bytes());
    let frame = model.frame();
    assert_eq!(frame.columns, 2);
    assert_eq!(frame.cells[0].text, "界");
    assert_eq!(frame.cells[1].text, "");

    model.resize(1, 2);
    assert_eq!(model.frame().columns, 2);
}

#[test]
fn terminal_responses_are_returned_to_the_pty() {
    let mut model = TerminalModel::new(10, 4);
    model.feed(b"abc\x1b[6n");
    assert_eq!(model.take_responses(), b"\x1b[1;4R");
}

#[test]
fn alternate_screen_preserves_the_shell_contents() {
    let mut model = TerminalModel::new(12, 3);
    model.feed(b"shell\x1b[?1049hprogram\x1b[?1049l");
    assert_eq!(model.frame().cells[0].text, "s");
}
