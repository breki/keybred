//! The tabs, folders and recent terminals saved with the workspace.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agent_session::AgentSession;
use crate::bombyx::ProjectKey;
use crate::pane_layout::{Axis, Pane};
use crate::preferences::write_config;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct TabLocation {
    // For VM tabs this is the workstation cwd. Bombyx resolves the guest checkout.
    pub(crate) directory: PathBuf,
    pub(crate) project: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) agent: Option<AgentSession>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bombyx: Option<crate::bombyx::Target>,
}

impl TabLocation {
    pub(crate) fn resolve(&self, fallback: &Path) -> PathBuf {
        std::iter::once(self.directory.as_path())
            .chain(self.project.as_deref())
            .find(|path| path.is_absolute() && path.is_dir())
            .unwrap_or(fallback)
            .to_owned()
    }

    pub(crate) fn sidebar_group(&self) -> SidebarGroup {
        self.bombyx.as_ref().map_or_else(
            || SidebarGroup::Local(self.project.clone()),
            |target| SidebarGroup::Bombyx(ProjectKey::from(target)),
        )
    }
}

#[test]
fn workspace_round_trips_remote_identity_and_agent_session() {
    let remote = TabLocation {
        directory: PathBuf::from("local-launch-folder"),
        bombyx: Some(crate::bombyx::Target {
            name: "fixture".into(),
            host: "vmhost".into(),
            program: crate::session::TabProgram::Claude,
        }),
        agent: Some(AgentSession {
            program: crate::session::TabProgram::Claude,
            id: Some(uuid::Uuid::from_u128(42)),
        }),
        ..Default::default()
    };
    let saved = Workspace {
        tabs: vec![remote],
        ..Default::default()
    };
    assert_eq!(
        Workspace::decode(&serde_json::to_string(&saved).unwrap()).unwrap(),
        saved,
    );
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Workspace {
    pub(crate) tabs: Vec<TabLocation>,
    pub(crate) active: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) layout: Option<Pane>,
    #[serde(default, skip_serializing_if = "SidebarState::is_default")]
    pub(crate) sidebar: SidebarState,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) transcripts: BTreeMap<usize, Axis>, // Saved tab indices.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) auxiliary: BTreeMap<usize, AuxiliaryState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) recent: Vec<RecentTerminal>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AuxiliaryPane {
    Transcript,
    Shell,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct AuxiliaryState {
    pub(crate) axis: Axis,
    pub(crate) proportion: u8,
    pub(crate) visible: Option<AuxiliaryPane>,
    pub(crate) transcript: bool,
    pub(crate) shell_directory: Option<PathBuf>,
    #[serde(default)]
    pub(crate) focused: bool,
}

impl AuxiliaryState {
    pub(crate) const DEFAULT_PROPORTION: u8 = 50;
    pub(crate) const MIN_PROPORTION: u8 = 20;
    pub(crate) const MAX_PROPORTION: u8 = 80;

    pub(crate) fn new(axis: Axis) -> Self {
        Self {
            axis,
            proportion: Self::DEFAULT_PROPORTION,
            visible: None,
            transcript: false,
            shell_directory: None,
            focused: false,
        }
    }

    pub(crate) fn legacy_transcript(axis: Axis) -> Self {
        Self {
            visible: Some(AuxiliaryPane::Transcript),
            transcript: true,
            ..Self::new(axis)
        }
    }

    pub(crate) fn remap(
        legacy: BTreeMap<usize, Axis>,
        saved: BTreeMap<usize, Self>,
        ids: &[Option<usize>],
    ) -> BTreeMap<usize, Self> {
        legacy
            .into_iter()
            .map(|(index, axis)| (index, Self::legacy_transcript(axis)))
            .chain(saved)
            .filter_map(|(index, state)| {
                ids.get(index).copied().flatten().map(|id| (id, state))
            })
            .collect()
    }
}

#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize,
)]
#[serde(untagged)]
pub(crate) enum SidebarGroup {
    // Keep saved local groups as paths and the ungrouped row as null.
    Local(Option<PathBuf>),
    Bombyx(ProjectKey),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct SidebarState {
    pub(crate) hidden: bool,
    pub(crate) saved_collapsed: bool,
    pub(crate) collapsed: BTreeSet<SidebarGroup>,
    pub(crate) width: u16,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            hidden: false,
            saved_collapsed: false,
            collapsed: BTreeSet::new(),
            width: 242,
        }
    }
}

impl SidebarState {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecentTerminal {
    // `save` converts a live tab ID to a zero-based position; `restore` maps it back.
    Open(usize),
    Closed(TabLocation),
}

#[derive(Default)]
pub(crate) struct RecentTerminals(Vec<RecentTerminal>);

impl RecentTerminals {
    pub(crate) fn restore(
        mut saved: Vec<RecentTerminal>,
        restored_ids: &[Option<usize>],
        active_id: usize,
    ) -> Self {
        let mut open = std::collections::HashSet::new();
        saved.retain_mut(|entry| match entry {
            RecentTerminal::Open(index) => {
                if let Some(id) = restored_ids.get(*index).copied().flatten()
                    && open.insert(id)
                {
                    *index = id;
                    return true;
                }
                false
            }
            RecentTerminal::Closed(_) => true,
        });
        for id in restored_ids.iter().flatten().rev() {
            if open.insert(*id) {
                saved.push(RecentTerminal::Open(*id));
            }
        }
        let mut visits = Self(saved);
        visits.visit(active_id);
        visits.trim();
        visits
    }

    pub(crate) fn entries(&self) -> &[RecentTerminal] {
        &self.0
    }

    pub(crate) fn previous_open(&self, active: usize) -> Option<usize> {
        self.0.iter().find_map(|entry| match entry {
            RecentTerminal::Open(id) if *id != active => Some(*id),
            _ => None,
        })
    }

    pub(crate) fn visit(&mut self, id: usize) {
        self.0.retain(|entry| *entry != RecentTerminal::Open(id));
        self.0.insert(0, RecentTerminal::Open(id));
    }

    pub(crate) fn close(&mut self, id: usize, location: TabLocation) {
        let closed = RecentTerminal::Closed(location);
        if let Some(entry) = self
            .0
            .iter_mut()
            .find(|entry| **entry == RecentTerminal::Open(id))
        {
            *entry = closed;
        } else {
            self.0.push(closed);
        }
        self.trim();
    }

    pub(crate) fn forget_closed(&mut self, index: usize) {
        if matches!(self.0.get(index), Some(RecentTerminal::Closed(_))) {
            self.0.remove(index);
        }
    }

    pub(crate) fn detach_project(&mut self, root: &Path) {
        for entry in &mut self.0 {
            if let RecentTerminal::Closed(location) = entry
                && location.project.as_deref() == Some(root)
            {
                location.project = None;
            }
        }
    }

    pub(crate) fn save(&self, open_ids: &[usize]) -> Vec<RecentTerminal> {
        self.0
            .iter()
            .filter_map(|entry| match entry {
                RecentTerminal::Open(id) => open_ids
                    .iter()
                    .position(|key| key == id)
                    .map(RecentTerminal::Open),
                RecentTerminal::Closed(_) => Some(entry.clone()),
            })
            .collect()
    }

    fn trim(&mut self) {
        let mut closed = 0;
        self.0.retain(|entry| {
            if matches!(entry, RecentTerminal::Closed(_)) {
                closed += 1;
                closed <= 50
            } else {
                true
            }
        });
    }
}

impl Workspace {
    pub(crate) fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(contents) => Self::decode(&contents),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Self::default())
            }
            Err(error) => Err(error),
        }
    }

    fn decode(contents: &str) -> io::Result<Self> {
        let mut workspace: Self = serde_json::from_str(contents)?;
        workspace.active =
            workspace.active.min(workspace.tabs.len().saturating_sub(1));
        for tab in &mut workspace.tabs {
            if tab.project.as_ref().is_some_and(|root| !root.is_absolute()) {
                tab.project = None;
            }
        }
        for entry in &mut workspace.recent {
            if let RecentTerminal::Closed(location) = entry
                && location
                    .project
                    .as_ref()
                    .is_some_and(|root| !root.is_absolute())
            {
                location.project = None;
            }
        }
        Ok(workspace)
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        write_config(path, &serde_json::to_string_pretty(self)?)
    }
}

pub(crate) fn workspace_path(terminal_config: &Path) -> PathBuf {
    terminal_config.with_file_name("workspace.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_sidebar_uses_the_default_width() {
        let previous = r#"{"tabs":[],"active":0,"sidebar":{"hidden":true}}"#;
        let sidebar = Workspace::decode(previous).unwrap().sidebar;
        assert!(sidebar.hidden);
        assert_eq!(sidebar.width, SidebarState::default().width);
    }

    #[test]
    fn sidebar_groups_bombyx_terminals_by_project_and_host() {
        let location = |host, program| TabLocation {
            bombyx: Some(crate::bombyx::Target {
                name: "jutro".into(),
                host,
                program,
            }),
            ..TabLocation::default()
        };
        let shell =
            location("frosti".into(), crate::session::TabProgram::Shell);
        let codex =
            location("frosti".into(), crate::session::TabProgram::Codex);
        let other = location("other".into(), crate::session::TabProgram::Shell);
        assert_eq!(shell.sidebar_group(), codex.sidebar_group());
        assert_ne!(shell.sidebar_group(), other.sidebar_group());

        let mut state: SidebarState =
            serde_json::from_str(r#"{"collapsed":[null,"old-project"]}"#)
                .unwrap();
        assert!(state.collapsed.contains(&SidebarGroup::Local(None)));
        assert!(state.collapsed.contains(&SidebarGroup::Local(Some(
            PathBuf::from("old-project")
        ))));
        state.collapsed.insert(shell.sidebar_group());
        let decoded: SidebarState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap())
                .unwrap();
        assert_eq!(decoded, state);
    }

    #[test]
    fn detaching_recent_terminals_preserves_their_launch_folders() {
        let root = PathBuf::from("project");
        let directory = root.join("worktree");
        let mut recent =
            RecentTerminals(vec![RecentTerminal::Closed(TabLocation {
                directory: directory.clone(),
                project: Some(root.clone()),
                agent: None,
                bombyx: None,
            })]);
        recent.detach_project(Path::new("other"));
        assert!(
            matches!(&recent.entries()[0], RecentTerminal::Closed(location) if location.project.is_some())
        );
        recent.detach_project(&root);
        assert_eq!(
            recent.entries(),
            [RecentTerminal::Closed(TabLocation {
                directory,
                project: None,
                agent: None,
                bombyx: None,
            })]
        );
    }
    use crate::session::TabProgram;
    use uuid::Uuid;

    #[test]
    fn workspace_preserves_tab_order_directories_and_active_tab() {
        let current = std::env::current_dir().unwrap();
        let workspace = Workspace {
            active: 1,
            transcripts: BTreeMap::from([(1, Axis::Vertical)]),
            auxiliary: BTreeMap::from([(
                0,
                AuxiliaryState {
                    proportion: 65,
                    visible: Some(AuxiliaryPane::Shell),
                    transcript: true,
                    shell_directory: Some(current.clone()),
                    focused: true,
                    ..AuxiliaryState::new(Axis::Vertical)
                },
            )]),
            recent: Vec::new(),
            layout: Some(Pane::split(
                crate::pane_layout::Axis::Horizontal,
                Pane::Terminal(0),
                Pane::Terminal(1),
            )),
            sidebar: SidebarState {
                hidden: true,
                saved_collapsed: true,
                collapsed: BTreeSet::from([SidebarGroup::Local(None)]),
                width: 320,
            },
            tabs: vec![
                TabLocation {
                    directory: current.clone(),
                    project: None,
                    agent: None,
                    bombyx: None,
                },
                TabLocation {
                    directory: current.join("sub dir"),
                    project: Some(current),
                    agent: None,
                    bombyx: None,
                },
            ],
        };
        assert_eq!(
            Workspace::decode(&serde_json::to_string(&workspace).unwrap())
                .unwrap(),
            workspace
        );
        assert_eq!(
            workspace.tabs[1].resolve(&workspace.tabs[0].directory),
            workspace.tabs[0].directory
        );
        let directory = std::env::temp_dir()
            .join(format!("keybred-workspace-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let path = workspace_path(&directory.join("terminal.conf"));
        assert_eq!(Workspace::load(&path).unwrap(), Workspace::default());
        workspace.save(&path).unwrap();
        assert_eq!(Workspace::load(&path).unwrap(), workspace);
        fs::write(&path, "invalid").unwrap();
        assert!(Workspace::load(&path).is_err());
        fs::remove_dir_all(directory).unwrap();
        let remapped = AuxiliaryState::remap(
            BTreeMap::from([
                (0, Axis::Horizontal),
                (1, Axis::Vertical),
                (2, Axis::Horizontal),
            ]),
            workspace.auxiliary,
            &[Some(10), Some(20), None],
        );
        assert_eq!(remapped.len(), 2);
        assert_eq!(remapped[&10].visible, Some(AuxiliaryPane::Shell));
        assert!(remapped[&10].focused);
        assert_eq!(
            remapped[&20],
            AuxiliaryState::legacy_transcript(Axis::Vertical)
        );
    }

    #[test]
    fn invalid_active_index_and_relative_folders_have_safe_fallbacks() {
        let workspace = Workspace::decode(
            r#"{"tabs":[{"directory":"relative", "project":"relative"}], "active":99}"#,
        )
        .unwrap();
        let launch = std::env::current_dir().unwrap();
        assert_eq!(workspace.active, 0);
        assert_eq!(workspace.tabs[0].project, None);
        assert_eq!(workspace.tabs[0].resolve(&launch), launch);
    }

    #[test]
    fn preserves_distinct_agent_conversations_in_the_same_directory() {
        let project = std::env::current_dir().unwrap();
        let tabs = [
            (TabProgram::Codex, Some(Uuid::from_u128(1))),
            (TabProgram::Codex, Some(Uuid::from_u128(2))),
            (TabProgram::Claude, Some(Uuid::from_u128(3))),
            (TabProgram::Claude, None),
        ]
        .map(|(program, id)| TabLocation {
            directory: project.join("src"),
            project: Some(project.clone()),
            agent: Some(AgentSession { program, id }),
            bombyx: None,
        })
        .to_vec();
        let workspace = Workspace {
            tabs,
            active: 2,
            transcripts: BTreeMap::new(),
            auxiliary: BTreeMap::new(),
            recent: Vec::new(),
            layout: None,
            sidebar: SidebarState::default(),
        };
        assert_eq!(
            Workspace::decode(&serde_json::to_string(&workspace).unwrap())
                .unwrap(),
            workspace
        );
    }

    #[test]
    fn recent_history_remaps_open_tabs_and_keeps_closed_locations() {
        use RecentTerminal::{Closed, Open};
        let folder = TabLocation {
            directory: std::env::current_dir().unwrap(),
            ..TabLocation::default()
        };
        let mut recent = RecentTerminals::restore(
            vec![
                Open(1),
                Closed(folder.clone()),
                Open(0),
                Open(1),
                Open(9),
                Open(2),
            ],
            &[Some(10), Some(20), None, Some(40)],
            20,
        );
        assert_eq!(
            recent.entries(),
            &[Open(20), Closed(folder.clone()), Open(10), Open(40)]
        );
        recent.visit(10);
        recent.close(10, folder.clone());
        assert_eq!(
            recent.entries(),
            &[
                Closed(folder.clone()),
                Open(20),
                Closed(folder.clone()),
                Open(40)
            ]
        );
        recent.forget_closed(1);
        recent.forget_closed(2);
        recent.visit(50);
        assert_eq!(
            recent.save(&[20, 50]),
            vec![Open(1), Closed(folder), Open(0)]
        );
    }

    #[test]
    fn previous_open_terminal_tracks_focus_and_skips_closed_history() {
        let mut recent = RecentTerminals::default();
        recent.visit(1);
        assert_eq!(recent.previous_open(1), None);
        recent.visit(3);
        recent.visit(2);
        assert_eq!(recent.previous_open(2), Some(3));
        recent.visit(3);
        assert_eq!(recent.previous_open(3), Some(2));
        recent.close(2, TabLocation::default());
        assert_eq!(recent.previous_open(3), Some(1));
    }

    #[test]
    fn recent_history_caps_closed_entries_and_retains_open_tabs() {
        use RecentTerminal::{Closed, Open};
        let closed = TabLocation::default();
        let mut recent = RecentTerminals::restore(
            vec![Closed(closed.clone()); 55],
            &[Some(10)],
            10,
        );
        assert_eq!(recent.entries().len(), 51);
        assert_eq!(recent.entries()[0], Open(10));
        recent.close(99, closed);
        assert_eq!(recent.entries().len(), 51);
    }
}
