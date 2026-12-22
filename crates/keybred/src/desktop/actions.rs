//! Shared names and shortcuts for discoverable desktop actions.

use gpui::Keystroke;

use super::icons;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    QuickActions,
    NewTerminal,
    NewAgentSession,
    RestartAgent,
    ReconnectCodex,
    ReconnectBombyx,
    RecentTerminals,
    RecentSessions,
    NextTerminal,
    PreviousTerminal,
    NextSidebarTerminal,
    PreviousSidebarTerminal,
    PreviousOpenTerminal,
    NextAgentAttention,
    CloseTerminal,
    Settings,
    ProjectSettings,
    ToggleSidebar,
    FocusSidebar,
    ResizeSidebar,
    Layout,
    HidePane,
    Transcript,
    ToggleStreamFollow,
    AuxiliaryShell,
    ResizeAuxiliary,
    RotateAuxiliary,
    CopyMode,
    CopySelection,
    CopyGitBranch,
    CheckForUpdates,
    Paste,
    Quit,
}

impl Action {
    pub(super) const SEARCHABLE: &[Self] = &[
        Self::NewTerminal,
        Self::NewAgentSession,
        Self::RestartAgent,
        Self::ReconnectCodex,
        Self::ReconnectBombyx,
        Self::RecentTerminals,
        Self::RecentSessions,
        Self::NextTerminal,
        Self::PreviousTerminal,
        Self::NextSidebarTerminal,
        Self::PreviousSidebarTerminal,
        Self::PreviousOpenTerminal,
        Self::NextAgentAttention,
        Self::CloseTerminal,
        Self::Settings,
        Self::ProjectSettings,
        Self::ToggleSidebar,
        Self::FocusSidebar,
        Self::ResizeSidebar,
        Self::Layout,
        Self::HidePane,
        Self::Transcript,
        Self::ToggleStreamFollow,
        Self::AuxiliaryShell,
        Self::ResizeAuxiliary,
        Self::RotateAuxiliary,
        Self::CopyMode,
        Self::CopySelection,
        Self::CopyGitBranch,
        Self::CheckForUpdates,
        Self::Paste,
        Self::Quit,
    ];

    fn details(self) -> (&'static str, &'static str) {
        match self {
            Self::CopyGitBranch => ("Copy full Git branch name", ""),
            Self::CheckForUpdates => ("Check for Updates", ""),
            Self::QuickActions => ("Quick Actions", "Ctrl+Shift+A"),
            Self::NewTerminal => ("New terminal tab", "Ctrl+O"),
            Self::NewAgentSession => {
                ("New session with the current agent", "Ctrl+Shift+T")
            }
            Self::RestartAgent => ("Restart agent", "Ctrl+Alt+Shift+E"),
            Self::ReconnectCodex => {
                ("Reconnect Codex to shared server", "Ctrl+Alt+Shift+R")
            }
            Self::ReconnectBombyx => {
                ("Reconnect Bombyx terminal", "Ctrl+Shift+B")
            }
            Self::RecentTerminals => ("Recent terminals", "Ctrl+Alt+,"),
            Self::RecentSessions => {
                ("Recent agent sessions", "Ctrl+Alt+Shift+T")
            }
            Self::NextTerminal => ("Next terminal tab", "Ctrl+Tab"),
            Self::PreviousTerminal => {
                ("Previous terminal tab", "Ctrl+Shift+Tab")
            }
            Self::NextSidebarTerminal => {
                ("Next terminal in sidebar order", "Ctrl+Shift+Down")
            }
            Self::PreviousSidebarTerminal => {
                ("Previous terminal in sidebar order", "Ctrl+Shift+Up")
            }
            Self::PreviousOpenTerminal => {
                ("Switch to previous open terminal", "Ctrl+,")
            }
            Self::NextAgentAttention => {
                ("Next agent needing attention", "Ctrl+Shift+K")
            }
            Self::CloseTerminal => ("End active terminal", "Ctrl+Shift+W"),
            Self::Settings => ("Terminal settings", "Ctrl+Alt+S"),
            Self::ProjectSettings => {
                ("Project appearance settings", "Ctrl+Alt+Shift+S")
            }
            Self::ToggleSidebar => {
                ("Show or hide Projects sidebar", "Ctrl+Alt+B")
            }
            Self::FocusSidebar => ("Focus Projects sidebar", "Ctrl+Alt+L"),
            Self::ResizeSidebar => ("Resize Projects sidebar", "Ctrl+Alt+R"),
            Self::Layout => ("Choose pane layout", "Ctrl+Alt+Shift+L"),
            Self::HidePane => ("Hide active pane", "Ctrl+Alt+W"),
            Self::Transcript => ("Show or hide Session Stream", "Ctrl+Alt+2"),
            Self::ToggleStreamFollow => {
                ("Pause or resume Session Stream", "Ctrl+Shift+F")
            }
            Self::AuxiliaryShell => {
                ("Show or hide session shell", "Ctrl+Alt+1")
            }
            Self::ResizeAuxiliary => {
                ("Resize auxiliary split", "Ctrl+Alt+Shift+F")
            }
            Self::RotateAuxiliary => {
                ("Switch auxiliary split direction", "Ctrl+Alt+Shift+O")
            }
            Self::CopyMode => ("Enter terminal copy mode", "Ctrl+Shift+X"),
            Self::CopySelection => ("Copy terminal selection", "Ctrl+Shift+C"),
            Self::Paste => ("Paste into terminal", "Ctrl+Shift+V"),
            Self::Quit => ("Quit Keybred", "Ctrl+Shift+Q"),
        }
    }

    pub(super) fn title(self) -> &'static str {
        self.details().0
    }

    pub(super) fn shortcut(self) -> &'static str {
        self.details().1
    }

    pub(super) fn icon(self) -> Option<&'static str> {
        match self {
            Self::Settings | Self::ProjectSettings => Some(icons::SETTINGS),
            Self::Layout => Some(icons::LAYOUT),
            Self::Transcript => Some(icons::TRANSCRIPT),
            Self::ToggleStreamFollow => Some(icons::FOLLOW),
            Self::AuxiliaryShell => Some(icons::SHELL),
            Self::RotateAuxiliary => Some(icons::SWITCH_SPLIT),
            Self::HidePane => Some(icons::HIDE_PANE),
            Self::RecentTerminals
            | Self::RecentSessions
            | Self::PreviousOpenTerminal => Some(icons::RECENT),
            Self::NextAgentAttention => Some(icons::NEEDS_INPUT),
            _ => None,
        }
    }

    #[cfg(test)]
    fn keystroke(self) -> Keystroke {
        let binding = self.shortcut().replace('+', "-").to_ascii_lowercase();
        Keystroke::parse_with_os(&binding, gpui::OperatingSystem::Unknown)
            .expect("valid action shortcut")
    }

    pub(super) fn matches_query(self, query: &str) -> bool {
        let label = self.title().to_ascii_lowercase();
        let binding = self.shortcut().to_ascii_lowercase();
        query
            .to_ascii_lowercase()
            .split_whitespace()
            .all(|word| label.contains(word) || binding.contains(word))
    }

    pub(super) fn matches(self, stroke: &Keystroke) -> bool {
        let binding = self.shortcut();
        let key = binding.rsplit('+').next().unwrap_or(binding);
        let mods = &stroke.modifiers;
        !binding.is_empty()
            && mods.control
            && !mods.platform
            && !mods.function
            && mods.alt == binding.contains("+Alt+")
            && mods.shift == binding.contains("+Shift+")
            && (stroke.key.eq_ignore_ascii_case(key)
                || key == "," && stroke.key == "comma")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_bindings_match_exactly_one_action() {
        let actions = std::iter::once(Action::QuickActions)
            .chain(Action::SEARCHABLE.iter().copied())
            .collect::<Vec<_>>();
        for action in &actions {
            if action.shortcut().is_empty() {
                continue;
            }
            let key = action.keystroke();
            assert!(action.matches(&key), "{}", action.shortcut());
            assert_eq!(
                actions.iter().filter(|other| other.matches(&key)).count(),
                1
            );
        }
        assert!(
            Action::RecentTerminals
                .matches(&Keystroke::parse("ctrl-alt-comma").unwrap())
        );
        assert!(
            !Action::QuickActions
                .matches(&Keystroke::parse("ctrl-alt-shift-a").unwrap())
        );
    }

    #[test]
    fn projects_sidebar_shortcuts_match_their_actions() {
        assert!(
            Action::FocusSidebar
                .matches(&Keystroke::parse("ctrl-alt-l").unwrap())
        );
        assert!(Action::SEARCHABLE.iter().any(|action| {
            action.matches(&Keystroke::parse("ctrl-alt-r").unwrap())
                && action.matches_query("resize projects sidebar")
        }));
    }

    #[test]
    fn auxiliary_panes_use_adjacent_number_shortcuts() {
        for (action, binding) in [
            (Action::AuxiliaryShell, "ctrl-alt-1"),
            (Action::Transcript, "ctrl-alt-2"),
            (Action::ToggleStreamFollow, "ctrl-shift-f"),
        ] {
            assert!(action.matches(&Keystroke::parse(binding).unwrap()));
        }
        for old_binding in [
            "ctrl-alt-v",
            "ctrl-alt-shift-v",
            "ctrl-alt-f",
            "ctrl-shift-j",
        ] {
            let key = Keystroke::parse(old_binding).unwrap();
            assert!(
                !Action::SEARCHABLE.iter().any(|action| action.matches(&key))
            );
        }
    }

    #[test]
    fn previous_open_terminal_shortcut_is_searchable() {
        let key = Keystroke::parse("ctrl-comma").unwrap();
        assert!(Action::SEARCHABLE.iter().any(|action| {
            action.matches(&key)
                && action.matches_query("previous open terminal")
        }));
    }

    #[test]
    fn searches_names_and_shortcuts_case_insensitively() {
        assert!(Action::NewTerminal.matches_query("TAB new"));
        assert!(
            Action::NewTerminal.matches(&Keystroke::parse("ctrl-o").unwrap())
        );
        assert!(
            Action::NewAgentSession
                .matches(&Keystroke::parse("ctrl-shift-t").unwrap())
        );
        assert!(Action::RecentSessions.matches_query("agent Ctrl+Alt+Shift+T"));
        assert!(
            !Action::RecentTerminals.matches_query("agent Ctrl+Alt+Shift+T")
        );
        assert!(Action::Layout.matches_query(" "));
    }

    #[test]
    fn labeled_action_icons_are_embedded() {
        use gpui::AssetSource as _;

        assert_eq!(Action::Settings.icon(), Some(icons::SETTINGS));
        for action in Action::SEARCHABLE {
            if let Some(path) = action.icon() {
                assert!(icons::Icons.load(path).unwrap().is_some(), "{path}");
            }
        }
    }
}
