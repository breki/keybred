//! Shortcut descriptions and filtering shared by the cheatsheet.

use super::Action;

const CONTEXTUAL: &[(&str, &str, &str)] = &[
    (
        "Panes",
        "Focus adjacent pane in the active terminal",
        "Alt+Left/Right/Up/Down",
    ),
    ("Panes", "Resize focused split divider", "Arrows"),
    (
        "Projects",
        "Navigate focused sidebar",
        "Up/Down · Home/End · Tab/Shift+Tab",
    ),
    (
        "Projects",
        "Activate sidebar control or return to terminal",
        "Enter/Space · Esc",
    ),
    ("Projects", "Resize focused sidebar handle", "Left/Right"),
    (
        "Terminal",
        "Scroll one row, one page, or return to live output",
        "Shift+Up/Down · Shift+PageUp/PageDown · Shift+End",
    ),
    ("Terminal", "Open a link", "Ctrl+click"),
    (
        "Copy mode",
        "Move or extend selection",
        "Arrows · Shift+Arrows",
    ),
    ("Copy mode", "Move to line edges", "Home/End"),
    (
        "Copy mode",
        "Select characters or whole lines",
        "V · Shift+V",
    ),
    ("Copy mode", "Open selected link or exit", "Enter · Esc"),
    (
        "Session Stream",
        "Select blocks or extend selection",
        "Up/Down · Shift+Up/Down",
    ),
    (
        "Session Stream",
        "Choose a link or jump to first/last block",
        "Left/Right · Home/End",
    ),
    (
        "Session Stream",
        "Scroll or load older blocks",
        "PageUp/PageDown · Shift+PageUp",
    ),
    ("Session Stream", "Select all", "Ctrl+A"),
    (
        "Session Stream",
        "Copy selected blocks or whole messages",
        "Ctrl+Shift+C · Ctrl+Shift+M",
    ),
    (
        "Session Stream",
        "Open link, copy code, or toggle activity or voice transcript",
        "Enter",
    ),
    (
        "Session Stream",
        "Open image or return to terminal",
        "I · Tab/Esc",
    ),
    (
        "Image viewer",
        "Pan, change image, zoom, or fit",
        "Arrows · PageUp/PageDown · +/− · 0",
    ),
    (
        "Dialogs",
        "Resize or maximize the dialog",
        super::super::super::dialog::SIZE_SHORTCUTS,
    ),
    (
        "Dialogs",
        "Navigate, activate, or cancel",
        "Tab/Shift+Tab · Arrows · Enter · Esc",
    ),
    (
        "Open Project",
        "Browse for a folder",
        super::super::project_picker::BROWSE_SHORTCUT,
    ),
    (
        "Recent Terminals",
        "Switch Open and History",
        super::super::recent::VIEW_SHORTCUT,
    ),
    (
        "Recent Terminals",
        "Place selected live terminal in a pane",
        super::super::recent::PLACE_SHORTCUT,
    ),
    (
        "Settings",
        "Select Appearance or Interface",
        "Alt+1 · Alt+2",
    ),
    (
        "Settings",
        "Adjust field, open choices, save or cancel",
        "Arrows · Space · Enter · Esc",
    ),
];

pub(super) fn rows(
    query: &str,
) -> Vec<(&'static str, &'static str, &'static str)> {
    let query = query.to_lowercase().replace("control", "ctrl");
    let mut rows = std::iter::once(Action::QuickActions)
        .chain(Action::SEARCHABLE.iter().copied())
        .filter(|action| !action.shortcut().is_empty())
        .map(|action| {
            (action.shortcut_group(), action.title(), action.shortcut())
        })
        .chain(CONTEXTUAL.iter().copied())
        .filter(|(group, label, keys)| {
            let haystack = format!("{group} {label} {keys}").to_lowercase();
            query.split_whitespace().all(|word| haystack.contains(word))
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(group, _, _)| *group);
    rows
}

#[test]
fn search_finds_live_bindings_and_focused_shortcuts() {
    assert!(
        rows("ctrl+shift+i stream")
            .iter()
            .any(|(_, _, keys)| *keys == Action::Transcript.shortcut())
    );
    assert!(
        rows("recent ctrl+enter")
            .iter()
            .any(|(_, _, keys)| *keys == super::super::recent::PLACE_SHORTCUT)
    );
    assert_eq!(rows("next terminal tab"), []);
}
