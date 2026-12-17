//! Embedded artwork for terminal tabs and application actions.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

pub(super) const CODEX: &str = "codex.svg";
pub(super) const CLAUDE: &str = "claudecode.svg";
pub(super) const WORKING: &str = "working.svg";
pub(super) const RESPONSE_READY: &str = "response-ready.svg";
pub(super) const NEEDS_INPUT: &str = "needs-input.svg";
pub(super) const KEYBRED: &[u8] = include_bytes!("../../assets/keybred.png");
pub(super) const SETTINGS: &str = "settings.svg";
pub(super) const LAYOUT: &str = "layout.svg";
pub(super) const TRANSCRIPT: &str = "transcript.svg";
pub(super) const HIDE_PANE: &str = "hide-pane.svg";
pub(super) const RECENT: &str = "recent.svg";
pub(super) const SHELL: &str = "shell.svg";
pub(super) const SWITCH_SPLIT: &str = "switch-split.svg";
pub(super) const LOAD_OLDER: &str = "load-older.svg";
pub(super) const FOLLOW: &str = "follow.svg";
pub(super) const PAUSE: &str = "pause.svg";
pub(super) const REMOTE_PROJECT: &str = "remote-project.svg";

const ASSETS: &[(&str, &[u8])] = &[
    (
        CODEX,
        concat!(
            include_str!("../../assets/icons/codex.svg"),
            "\n<!--\n",
            include_str!("../../assets/icons/LICENSE.lobe-icons"),
            "-->\n",
        )
        .as_bytes(),
    ),
    (
        CLAUDE,
        concat!(
            include_str!("../../assets/icons/claudecode.svg"),
            "\n<!--\n",
            include_str!("../../assets/icons/LICENSE.lobe-icons"),
            "-->\n",
        )
        .as_bytes(),
    ),
    (WORKING, include_bytes!("../../assets/icons/working.svg")),
    (
        RESPONSE_READY,
        include_bytes!("../../assets/icons/response-ready.svg"),
    ),
    (
        NEEDS_INPUT,
        include_bytes!("../../assets/icons/needs-input.svg"),
    ),
    (SETTINGS, include_bytes!("../../assets/icons/settings.svg")),
    (LAYOUT, include_bytes!("../../assets/icons/layout.svg")),
    (
        TRANSCRIPT,
        include_bytes!("../../assets/icons/transcript.svg"),
    ),
    (
        HIDE_PANE,
        include_bytes!("../../assets/icons/hide-pane.svg"),
    ),
    (RECENT, include_bytes!("../../assets/icons/recent.svg")),
    (SHELL, include_bytes!("../../assets/icons/shell.svg")),
    (
        SWITCH_SPLIT,
        include_bytes!("../../assets/icons/switch-split.svg"),
    ),
    (
        LOAD_OLDER,
        include_bytes!("../../assets/icons/load-older.svg"),
    ),
    (FOLLOW, include_bytes!("../../assets/icons/follow.svg")),
    (PAUSE, include_bytes!("../../assets/icons/pause.svg")),
    (
        REMOTE_PROJECT,
        include_bytes!("../../assets/icons/remote-project.svg"),
    ),
];

pub(super) struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ASSETS.iter().find_map(|&(name, data)| {
            (name == path).then_some(Cow::Borrowed(data))
        }))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ASSETS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|&(name, _)| SharedString::from(name))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_embedded_icons_without_external_files() {
        let paths = Icons.list("").unwrap();
        assert_eq!(paths.len(), 16);
        for path in paths {
            let bytes = Icons.load(&path).unwrap().unwrap();
            assert!(bytes.starts_with(b"<svg"));
        }
        assert_eq!(Icons.load("unavailable.svg").unwrap(), None);
        assert_eq!(Icons.list("codex").unwrap(), [CODEX]);
    }

    #[test]
    fn carries_the_license_in_each_provider_icon() {
        let notice = include_str!("../../assets/icons/LICENSE.lobe-icons");
        for path in [CODEX, CLAUDE] {
            let image = Icons.load(path).unwrap().unwrap();
            assert!(std::str::from_utf8(&image).unwrap().contains(notice));
        }
    }
}
