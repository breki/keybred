//! Shared names and shortcuts for discoverable desktop actions.

use gpui::Keystroke;

use super::icons;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    QuickActions,
    KeyboardShortcuts,
    NewTerminal,
    NewAgentSession,
    RestartAgent,
    ReconnectTerminal,
    RecentTerminals,
    RecentSessions,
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
    LargerText,
    CopyMode,
    CopySelection,
    CopyGitBranch,
    CheckForUpdates,
    Paste,
    Quit,
}

impl Action {
    pub(super) const SEARCHABLE: &[Self] = &[
        Self::KeyboardShortcuts,
        Self::NewTerminal,
        Self::NewAgentSession,
        Self::RestartAgent,
        Self::ReconnectTerminal,
        Self::RecentTerminals,
        Self::RecentSessions,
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
        Self::LargerText,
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
            Self::KeyboardShortcuts => ("Keyboard Shortcuts", "Ctrl+Shift+/"),
            Self::NewTerminal => ("Open Project", "Ctrl+Shift+O"),
            Self::NewAgentSession => {
                ("New session with the current agent", "Ctrl+Shift+T")
            }
            Self::RestartAgent => ("Restart agent", "Ctrl+Alt+Shift+E"),
            Self::ReconnectTerminal => {
                ("Reconnect active terminal", "Ctrl+Shift+B")
            }
            Self::RecentTerminals => ("Recent terminals", "Ctrl+Alt+,"),
            Self::RecentSessions => ("Recent agent sessions", "Ctrl+Shift+S"),
            Self::NextSidebarTerminal => {
                ("Next terminal in sidebar order", "Ctrl+Alt+J")
            }
            Self::PreviousSidebarTerminal => {
                ("Previous terminal in sidebar order", "Ctrl+Alt+K")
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
            Self::ResizeSidebar => {
                ("Resize Projects sidebar", "Ctrl+Alt+Shift+L")
            }
            Self::Layout => ("Choose pane layout", ""),
            Self::HidePane => ("Hide active pane", "Ctrl+Alt+W"),
            Self::Transcript => ("Show or hide Session Stream", "Ctrl+Shift+I"),
            Self::ToggleStreamFollow => {
                ("Pause or resume Session Stream", "Ctrl+Shift+L")
            }
            Self::AuxiliaryShell => {
                ("Show or hide session shell", "Ctrl+Shift+H")
            }
            Self::ResizeAuxiliary => {
                ("Resize auxiliary split", "Ctrl+Alt+Shift+J")
            }
            Self::RotateAuxiliary => {
                ("Switch auxiliary split direction", "Alt+Shift+\\")
            }
            Self::LargerText => ("Toggle larger terminal text", "Ctrl+Alt+Z"),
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

    pub(super) fn shortcut_group(self) -> &'static str {
        match self {
            Self::Transcript | Self::ToggleStreamFollow => "Session Stream",
            Self::AuxiliaryShell
            | Self::ResizeAuxiliary
            | Self::RotateAuxiliary
            | Self::HidePane
            | Self::Layout => "Panes",
            Self::FocusSidebar | Self::ResizeSidebar | Self::ToggleSidebar => {
                "Projects"
            }
            Self::LargerText
            | Self::CopyMode
            | Self::CopySelection
            | Self::Paste => "Terminal",
            _ => "Workspace",
        }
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
        let keywords = match self {
            Self::NewTerminal => "new terminal tab",
            Self::LargerText => "zoom font size",
            Self::ReconnectTerminal => "codex shared server bombyx",
            _ => "",
        };
        query.to_ascii_lowercase().split_whitespace().all(|word| {
            label.contains(word)
                || binding.contains(word)
                || keywords.contains(word)
        })
    }

    pub(super) fn matches(self, stroke: &Keystroke) -> bool {
        shortcut_matches(self.shortcut(), stroke)
    }

    pub(super) fn reserves_workspace_key(self) -> bool {
        matches!(
            self,
            Self::NextAgentAttention
                | Self::NextSidebarTerminal
                | Self::PreviousSidebarTerminal
                | Self::AuxiliaryShell
                | Self::Transcript
                | Self::ToggleStreamFollow
        )
    }
}

pub(super) fn shortcut_matches(binding: &str, stroke: &Keystroke) -> bool {
    let Some((modifiers, key)) = binding.rsplit_once('+') else {
        return false;
    };
    let mods = &stroke.modifiers;
    // GPUI's Linux backend folds Shift into the resulting punctuation.
    let shifted_symbol = matches!(
        (key, stroke.key.as_str()),
        ("/", "?" | "question") | ("\\", "|" | "bar")
    );
    let shift = modifiers.contains("Shift");
    mods.control == modifiers.contains("Ctrl")
        && mods.alt == modifiers.contains("Alt")
        && (mods.shift || shift && shifted_symbol) == shift
        && mods.platform == modifiers.contains("Cmd")
        && !mods.function
        && (stroke.key.eq_ignore_ascii_case(key)
            || matches!(
                (key, stroke.key.as_str()),
                (",", "comma") | ("/", "slash") | ("\\", "backslash")
            )
            || shift && shifted_symbol)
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
    fn punctuation_accepts_platform_key_names_without_loose_modifiers() {
        for binding in
            ["ctrl-shift-/", "ctrl-shift-slash", "ctrl-shift-?", "ctrl-?"]
        {
            assert!(
                Action::KeyboardShortcuts
                    .matches(&Keystroke::parse(binding).unwrap())
            );
        }
        for binding in ["alt-shift-backslash", "alt-shift-|", "alt-|"] {
            assert!(
                Action::RotateAuxiliary
                    .matches(&Keystroke::parse(binding).unwrap())
            );
        }
        for binding in [
            "ctrl-alt-shift-backslash",
            "alt-backslash",
            "ctrl-alt-shift-o",
        ] {
            assert!(
                !Action::RotateAuxiliary
                    .matches(&Keystroke::parse(binding).unwrap())
            );
        }
        assert!(
            !Action::KeyboardShortcuts
                .matches(&Keystroke::parse("ctrl-/").unwrap())
        );
        assert!(
            !Action::NewTerminal.matches(&Keystroke::parse("ctrl-o").unwrap())
        );
    }

    #[test]
    fn auxiliary_control_letters_stay_reserved_when_unavailable() {
        for action in [
            Action::AuxiliaryShell,
            Action::Transcript,
            Action::ToggleStreamFollow,
        ] {
            assert!(action.reserves_workspace_key());
        }
        assert!(!Action::NewAgentSession.reserves_workspace_key());
    }

    #[test]
    fn projects_sidebar_shortcuts_match_their_actions() {
        assert!(
            Action::FocusSidebar
                .matches(&Keystroke::parse("ctrl-alt-l").unwrap())
        );
        assert!(Action::SEARCHABLE.iter().any(|action| {
            action.matches(&Keystroke::parse("ctrl-alt-shift-l").unwrap())
                && action.matches_query("resize projects sidebar")
        }));
    }

    #[test]
    fn sidebar_terminal_navigation_uses_control_alt_arrows() {
        for (action, binding, pane_binding) in [
            (Action::PreviousSidebarTerminal, "ctrl-alt-k", "ctrl-alt-up"),
            (Action::NextSidebarTerminal, "ctrl-alt-j", "ctrl-alt-down"),
        ] {
            assert!(action.matches(&Keystroke::parse(binding).unwrap()));
            assert!(!action.matches(&Keystroke::parse(pane_binding).unwrap()));
        }
    }

    #[test]
    fn auxiliary_panes_use_agreed_shortcuts() {
        for (action, binding) in [
            (Action::AuxiliaryShell, "ctrl-shift-h"),
            (Action::Transcript, "ctrl-shift-i"),
            (Action::ToggleStreamFollow, "ctrl-shift-l"),
            (Action::ResizeAuxiliary, "ctrl-alt-shift-j"),
            (Action::RotateAuxiliary, "alt-shift-backslash"),
        ] {
            assert!(action.matches(&Keystroke::parse(binding).unwrap()));
        }
        for old_binding in [
            "ctrl-alt-v",
            "ctrl-alt-shift-v",
            "ctrl-alt-f",
            "ctrl-shift-j",
            "ctrl-alt-1",
            "ctrl-alt-2",
            "ctrl-shift-f",
            "ctrl-tab",
            "ctrl-shift-tab",
        ] {
            let key = Keystroke::parse(old_binding).unwrap();
            assert!(
                !Action::SEARCHABLE.iter().any(|action| action.matches(&key))
            );
        }
    }

    #[test]
    fn larger_text_is_searchable_and_has_a_distinct_shortcut() {
        let key = Keystroke::parse("ctrl-alt-z").unwrap();
        assert!(Action::SEARCHABLE.iter().any(|action| {
            action.matches(&key) && action.matches_query("larger text")
        }));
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
        assert!(Action::NewTerminal.matches_query("PROJECT open"));
        assert!(
            Action::NewTerminal
                .matches(&Keystroke::parse("ctrl-shift-o").unwrap())
        );
        assert!(
            Action::NewAgentSession
                .matches(&Keystroke::parse("ctrl-shift-t").unwrap())
        );
        assert!(Action::RecentSessions.matches_query("agent Ctrl+Shift+S"));
        assert!(!Action::RecentTerminals.matches_query("agent Ctrl+Shift+S"));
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
