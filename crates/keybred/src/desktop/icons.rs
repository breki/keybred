//! Embedded artwork for the tab bar.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

pub(super) const CODEX: &str = "codex.svg";
pub(super) const CLAUDE: &str = "claudecode.svg";
pub(super) const WORKING: &str = "working.svg";
pub(super) const RESPONSE_READY: &str = "response-ready.svg";
pub(super) const NEEDS_INPUT: &str = "needs-input.svg";
pub(super) const KEYBRED: &[u8] = include_bytes!("../../assets/keybred.png");

const ASSETS: [(&str, &[u8]); 5] = [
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
    fn serves_all_tab_icons_without_external_files() {
        let paths = Icons.list("").unwrap();
        assert_eq!(paths.len(), 5);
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
