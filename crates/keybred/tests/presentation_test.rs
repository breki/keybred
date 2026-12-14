use keybred::presentation::{RowPlan, WindowEdge, resize_edge};
use keybred::terminal::TerminalModel;

#[test]
fn ascii_text_is_shaped_in_runs_instead_of_one_call_per_cell() {
    let mut model = TerminalModel::new(80, 2);
    model.feed(b"hello world\x1b[31mred\x1b[0m!");
    let frame = model.frame();
    let plan = RowPlan::new(&frame.cells[..80]);
    assert_eq!(plan.text.len(), 3);
    assert_eq!(plan.text[0].column, 0);
    assert_eq!(plan.text[0].text, "hello world");
    assert_eq!(plan.text[1].column, 11);
    assert_eq!(plan.text[1].text, "red");
    assert_eq!(plan.text[2].text, "!");
    assert!(plan.backgrounds.is_empty());
}

#[test]
fn unicode_hidden_cells_and_styles_keep_their_grid_positions() {
    let mut model = TerminalModel::new(20, 2);
    model.feed("ab界cč\u{030c}\x1b[8mZ\x1b[0md\x1b[1;3;4me ".as_bytes());
    let frame = model.frame();
    let plan = RowPlan::new(&frame.cells[..20]);
    let actual: Vec<_> = plan
        .text
        .iter()
        .map(|span| (span.column, span.text.as_str()))
        .collect();
    assert_eq!(
        actual,
        vec![
            (0, "ab"),
            (2, "界"),
            (4, "c"),
            (5, "č\u{030c}"),
            (7, "d"),
            (8, "e ")
        ]
    );
    let style = plan.text.last().unwrap();
    assert!(style.bold && style.italic && style.underline);
}

#[test]
fn backgrounds_are_coalesced_without_covering_wide_text() {
    let mut model = TerminalModel::new(10, 2);
    model.feed("\x1b[41m界ab\x1b[42mc\x1b[0m".as_bytes());
    let frame = model.frame();
    let plan = RowPlan::new(&frame.cells[..10]);
    assert_eq!(plan.backgrounds.len(), 2);
    assert_eq!(
        (plan.backgrounds[0].column, plan.backgrounds[0].columns),
        (0, 4)
    );
    assert_eq!(
        (plan.backgrounds[1].column, plan.backgrounds[1].columns),
        (4, 1)
    );
}

#[test]
fn resize_borders_cover_edges_and_corners_but_not_content() {
    for (x, y, edge) in [
        (0.0, 0.0, WindowEdge::TopLeft),
        (50.0, 0.0, WindowEdge::Top),
        (99.0, 0.0, WindowEdge::TopRight),
        (0.0, 50.0, WindowEdge::Left),
        (99.0, 50.0, WindowEdge::Right),
        (0.0, 99.0, WindowEdge::BottomLeft),
        (50.0, 99.0, WindowEdge::Bottom),
        (99.0, 99.0, WindowEdge::BottomRight),
    ] {
        assert_eq!(resize_edge(x, y, 100.0, 100.0, 6.0), Some(edge));
    }
    assert_eq!(resize_edge(50.0, 50.0, 100.0, 100.0, 6.0), None);
}
