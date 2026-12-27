//! Window chrome, tab selection, and ownership of live terminal views.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

mod agent_launch;
mod auxiliary;
mod bombyx_tabs;
mod cheatsheet;
mod confirmation;
mod dialogs;
mod image_preview;
mod live_view;
mod panes;
mod project_picker;
mod quick_actions;
mod quit;
mod recent;
mod session_picker;
mod sidebar;
mod status_bar;
mod updates;

use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, AppContext, Context, Decorations, Div, Entity,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, Render, ScrollHandle, Stateful, StatefulInteractiveElement, Styled,
    Svg, Transformation, Window, div, px, radians, rgb, svg,
};

use crate::agent_session::{AgentSession, AgentSessionProbe, CodexReference};
use crate::pane_layout::Pane;
use crate::preferences::InterfacePreferences;
use crate::presentation::resize_edge;
use crate::projects::{Projects, project_store};
use crate::session::TabProgram;
use crate::workspace::{
    RecentTerminals, SidebarState, TabLocation, Workspace, workspace_path,
};

use super::actions::Action;
use super::icons;
use super::tabs::{AttentionPass, Tabs};
use super::window_placement::WindowPlacement;
use super::{
    Appearance, Badge, InitialTabs, ProjectScope, RESIZE_BORDER, Shell,
    TerminalEvent, TerminalView, Tooltip, WindowProfile, benchmark,
    chrome_button, native_edge, settings, titlebar, ui_colors,
};
use auxiliary::Auxiliary;
use panes::PaneMenu;
use project_picker::ProjectPicker;
use quick_actions::QuickActions;
use quit::QuitDialog;
use recent::RecentDialog;
use session_picker::SessionPicker;
use status_bar::StatusBar;

#[derive(Clone, Copy)]
enum TerminalRole {
    Main,
    AuxiliaryShell,
}

struct Tab {
    view: Entity<TerminalView>,
    location: TabLocation,
    program: TabProgram,
}

struct AgentLookup {
    probe: Option<AgentSessionProbe>,
    saved: Option<AgentSession>,
    hint: Option<(CodexReference, bool)>,
    remote: bool,
}

impl AgentLookup {
    fn recorded(&self) -> Option<AgentSession> {
        self.probe
            .as_ref()
            .map(AgentSessionProbe::read)
            .or(self.saved)
    }

    fn read(self) -> Option<AgentSession> {
        let mut agent = self.recorded()?;
        if agent.program == TabProgram::Codex
            && let Some((reference, worked)) = self.hint
        {
            agent.id = if self.remote {
                reference
                    .id()
                    .or(agent.id.filter(|id| reference.matches(*id)))
            } else {
                reference.resolve_from(
                    agent.id,
                    worked,
                    self.probe.as_ref().and_then(AgentSessionProbe::codex_home),
                )
            };
        }
        Some(agent)
    }
}

impl Tab {
    fn agent_program(&self) -> Option<TabProgram> {
        if self.location.bombyx.is_some() && self.program == TabProgram::Shell {
            return None;
        }
        let program = self
            .location
            .agent
            .map_or(self.program, |agent| agent.program);
        (program != TabProgram::Shell).then_some(program)
    }

    fn restore_launch_error(&self, error: Option<&String>, cx: &mut gpui::App) {
        if let Some(error) = error {
            self.view.update(cx, |terminal, _| {
                terminal.status = Some(error.clone());
            });
        }
    }

    fn agent_lookup(&self, cx: &gpui::App) -> Option<AgentLookup> {
        let terminal = self.view.read(cx);
        let probe = terminal.session.agent_session_probe();
        let saved = self.location.agent;
        (probe.is_some() || saved.is_some()).then(|| AgentLookup {
            probe,
            saved,
            remote: self.location.bombyx.is_some(),
            hint: terminal
                .activity
                .as_ref()
                .and_then(crate::agent_activity::AgentActivity::codex_hint),
        })
    }

    fn agent_session(&self, cx: &gpui::App) -> Option<AgentSession> {
        self.agent_lookup(cx)?.read()
    }

    fn snapshot(&self, cx: &gpui::App) -> TabLocation {
        let mut location = self.location.clone();
        location.agent = self.agent_session(cx);
        if location.bombyx.is_none()
            && location.agent.is_none()
            && let Some(directory) =
                self.view.read(cx).session.working_directory()
        {
            location.directory = directory;
        }
        location
    }
}

pub(super) struct TerminalWindow {
    tabs: Tabs<Tab>,
    attention_pass: AttentionPass,
    layout: Pane,
    auxiliary: BTreeMap<usize, Auxiliary>,
    dialog_sizes: BTreeMap<dialogs::Kind, super::dialog::DialogSize>,
    dialog_resize_focus: Option<dialogs::Kind>,
    sidebar: SidebarState,
    bombyx_projects: Option<BTreeSet<crate::bombyx::ProjectKey>>,
    sidebar_selection: Option<sidebar::Target>,
    agent_launch: Option<agent_launch::AgentLaunch>,
    remove_project_dialog: Option<sidebar::RemoveProject>,
    image_preview: Option<image_preview::ImagePreview>,
    sidebar_scroll: ScrollHandle,
    pane_menu: Option<PaneMenu>,
    quick_actions: Option<QuickActions>,
    cheatsheet: Option<cheatsheet::Cheatsheet>,
    appearance: Appearance,
    interface: InterfacePreferences,
    default_interface_family: Option<gpui::SharedString>,
    preferences_path: Option<PathBuf>,
    shell_directory: Option<PathBuf>,
    projects: Projects,
    project_picker: Option<ProjectPicker>,
    label: &'static str,
    title_icon: Option<Arc<gpui::RenderImage>>,
    placement: Option<WindowPlacement>,
    quit_dialog: Option<QuitDialog>,
    recent: RecentTerminals,
    recent_dialog: Option<RecentDialog>,
    session_picker: Option<SessionPicker>,
    session_scan_running: bool,
    session_titles: BTreeMap<usize, String>,
    status_bar: Option<StatusBar>,
    updates: Option<updates::Updates>,
}

impl TerminalWindow {
    fn open_titlebar_settings(
        &mut self,
        _: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_selection = None;
        self.focus_active(window, cx);
        if let Some(terminal) = self.active() {
            terminal.update(cx, TerminalView::open_settings);
        }
    }

    pub(super) fn new(
        initial: InitialTabs,
        appearance: Appearance,
        observer: Option<&benchmark::PaintObserver>,
        profile: WindowProfile,
        shell_directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let WindowProfile {
            label,
            preferences_path,
            interface,
            app_id,
        } = profile;
        cx.set_global(super::UiColors::resolve(
            interface.theme,
            window.appearance(),
        ));
        Self::observe_window(window, cx);
        let projects = preferences_path
            .as_deref()
            .map(project_store)
            .map_or_else(Projects::default, |path| {
                Projects::load(&path).unwrap_or_else(|error| {
                    eprintln!("read saved projects: {error}");
                    Projects::default()
                })
            });
        let mut entries = initial.tabs.into_iter().map(|(shell, location)| {
            Self::make_tab(
                shell,
                location,
                (&appearance, &interface),
                observer.cloned(),
                preferences_path.as_deref(),
                &projects,
                cx,
            )
        });
        let mut tabs =
            Tabs::new(entries.next().expect("startup has a terminal"));
        for tab in entries {
            tabs.push(tab);
        }
        tabs.select(initial.active + 1);
        Self::observe_restored_tabs(&tabs, &initial.launch_errors, window, cx);
        if shell_directory.is_some() {
            sidebar::watch_session_titles(preferences_path.as_deref(), cx);
        }
        if let Some(tab) = tabs.active() {
            tab.view.read(cx).focus.clone().focus(window, cx);
        }
        let title_icon = load_title_icon(window, cx);
        let default_interface_family =
            default_interface_family(cx.text_system());
        let mut view = Self {
            tabs,
            attention_pass: AttentionPass::default(),
            layout: initial.layout,
            auxiliary: BTreeMap::new(),
            dialog_sizes: BTreeMap::new(),
            dialog_resize_focus: None,
            sidebar: initial.sidebar,
            bombyx_projects: None,
            sidebar_selection: None,
            agent_launch: None,
            remove_project_dialog: None,
            image_preview: None,
            sidebar_scroll: ScrollHandle::new(),
            pane_menu: None,
            quick_actions: None,
            cheatsheet: None,
            appearance,
            interface,
            default_interface_family,
            preferences_path,
            shell_directory,
            projects,
            project_picker: None,
            label,
            title_icon,
            placement: None,
            quit_dialog: None,
            recent: initial.recent,
            recent_dialog: None,
            session_picker: None,
            session_scan_running: false,
            session_titles: BTreeMap::new(),
            status_bar: observer.is_none().then(|| StatusBar::new(cx)),
            updates: updates::Updates::for_profile(app_id, observer.is_some()),
        };
        view.check_updates_at_launch(cx);
        view.restore_auxiliary(initial.auxiliary, window, cx);
        if view.shell_directory.is_some() {
            Self::discover_sidebar_bombyx(cx);
        }
        view.restore_bombyx(window, cx);
        view
    }

    fn observe_window(window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window
            .observe_window_appearance(move |window, cx| {
                let _ = view.update(cx, |view, cx| view.sync_theme(window, cx));
            })
            .detach();
        cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active() {
                view.visit_active(cx);
            }
        })
        .detach();
    }

    pub(super) fn track_placement(
        &mut self,
        placement: WindowPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        placement.restore_after_mapping(window);
        if placement.needs_tracking() {
            cx.observe_window_bounds(window, |view, window, _| {
                if let Some(placement) = &mut view.placement {
                    placement.capture(window);
                }
            })
            .detach();
        }
        self.placement = Some(placement);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ =
                view.update(cx, |view, cx| view.save_before_close(window, cx));
            true
        });
    }

    fn save_placement(&mut self, window: &Window) {
        if let Some(placement) = &mut self.placement {
            placement.save(window);
        }
    }

    pub(super) fn save_before_close(
        &mut self,
        window: &Window,
        cx: &gpui::App,
    ) {
        self.save_placement(window);
        if let Err(error) = self.save_workspace(Some(window), cx) {
            eprintln!("save workspace: {error}");
        }
    }

    fn save_workspace(
        &self,
        window: Option<&Window>,
        cx: &gpui::App,
    ) -> std::io::Result<()> {
        let Some(path) = self.preferences_path.as_deref().map(workspace_path)
        else {
            return Ok(());
        };
        let tabs = self
            .tabs
            .entries()
            .iter()
            .map(|(_, tab)| tab.snapshot(cx))
            .collect();
        let ids = self
            .tabs
            .entries()
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        Workspace {
            tabs,
            active: self.tabs.active_index(),
            recent: self.recent.save(&ids),
            layout: self.layout.remap(&mut |id| {
                ids.iter().position(|candidate| *candidate == id)
            }),
            sidebar: self.sidebar.clone(),
            transcripts: BTreeMap::new(),
            auxiliary: ids
                .iter()
                .enumerate()
                .filter_map(|(index, id)| {
                    self.auxiliary.get(id).map(|view| {
                        let mut state = view.snapshot(cx);
                        state.focused = window
                            .is_some_and(|window| view.has_focus(window, cx));
                        (index, state)
                    })
                })
                .collect(),
        }
        .save(&path)
    }

    fn observe_restored_tabs(
        tabs: &Tabs<Tab>,
        errors: &BTreeMap<usize, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (id, tab) in tabs.entries() {
            tab.restore_launch_error(errors.get(&(id - 1)), cx);
            Self::observe(*id, &tab.view, TerminalRole::Main, window, cx);
        }
    }

    pub(super) fn active(&self) -> Option<&Entity<TerminalView>> {
        self.tabs.active().map(|tab| &tab.view)
    }

    fn terminal_views(&self) -> impl Iterator<Item = &Entity<TerminalView>> {
        self.tabs
            .entries()
            .iter()
            .map(|(_, tab)| &tab.view)
            .chain(self.auxiliary.values().filter_map(Auxiliary::shell))
    }

    pub(super) fn interface_style<'a>(
        &'a self,
        cx: &'a gpui::App,
    ) -> &'a InterfacePreferences {
        self.active().map_or(&self.interface, |terminal| {
            terminal.read(cx).interface_style()
        })
    }

    fn sync_theme(&self, window: &Window, cx: &mut Context<Self>) {
        let colors = super::UiColors::resolve(
            self.interface_style(cx).theme,
            window.appearance(),
        );
        if colors.scheme == super::ui_colors(cx).scheme {
            return;
        }
        cx.set_global(colors);
        for terminal in self.terminal_views() {
            terminal.update(cx, |terminal, cx| {
                terminal.apply_theme(colors.scheme);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn observe(
        id: usize,
        terminal: &Entity<TerminalView>,
        role: TerminalRole,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let terminal_id = terminal.entity_id();
        cx.subscribe_in(terminal, window, move |view, _, event, window, cx| {
            match event {
                TerminalEvent::Closed
                    if matches!(role, TerminalRole::AuxiliaryShell) =>
                {
                    view.close_auxiliary_shell(id, window, cx);
                }
                TerminalEvent::Closed if view.tab(id).is_some_and(|tab| tab.view.entity_id() != terminal_id) => {}
                TerminalEvent::Closed if view.tab(id).is_some_and(|tab| tab.location.bombyx.is_some()) => {
                    if let Some(tab) = view.tab(id) {
                        tab.view.update(cx, |terminal, cx| {
                            terminal.status.get_or_insert_with(|| format!(
                                "Bombyx disconnected. Use {} ({}) to reconnect.",
                                Action::ReconnectTerminal.title(),
                                Action::ReconnectTerminal.shortcut(),
                            ));
                            cx.notify();
                        });
                    }
                }
                TerminalEvent::Closed => view.close_tab(id, window, cx),
                TerminalEvent::ActivityChanged => {
                    if view.tabs.active_id() == Some(id)
                        && window.is_window_active()
                    {
                        view.visit_active(cx);
                    }
                    cx.notify();
                }
                TerminalEvent::AppearanceSaved(appearance, interface) => {
                    view.appearance = appearance.clone();
                    view.interface = interface.clone();
                    for terminal in view.terminal_views() {
                        terminal.update(cx, |terminal, cx| {
                            terminal.global_appearance = appearance.clone();
                            terminal.interface = interface.clone();
                            terminal.reload_appearance(cx);
                        });
                    }
                    view.sync_theme(window, cx);
                    cx.notify();
                }
                TerminalEvent::InterfacePreviewChanged => {
                    view.sync_theme(window, cx);
                    cx.notify();
                }
                TerminalEvent::ProjectAppearanceSaved(root, appearance) => {
                    view.projects
                        .set_appearance(root.clone(), appearance.clone());
                    for (id, tab) in view.tabs.entries() {
                        if tab.location.project.as_ref() == Some(root) {
                            for terminal in std::iter::once(&tab.view).chain(
                                view.auxiliary
                                    .get(id)
                                    .and_then(Auxiliary::shell),
                            ) {
                                terminal.update(cx, |terminal, cx| {
                                    if let Some(project) = &mut terminal.project
                                    {
                                        project.appearance = appearance.clone();
                                        terminal.reload_appearance(cx);
                                    }
                                });
                            }
                        }
                    }
                    cx.notify();
                }
            }
        })
        .detach();
    }

    fn attach_tab(
        &mut self,
        shell: Shell,
        location: TabLocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = Self::make_tab(
            shell,
            location,
            (&self.appearance, &self.interface),
            None,
            self.preferences_path.as_deref(),
            &self.projects,
            cx,
        );
        let terminal = tab.view.clone();
        let previous = self.tabs.active_id();
        let id = self.tabs.push(tab);
        if let Some(previous) = previous {
            self.layout.place(previous, id, None);
        }
        self.recent.visit(id);
        Self::observe(id, &terminal, TerminalRole::Main, window, cx);
        self.project_picker = None;
        self.focus_active(window, cx);
    }

    fn make_tab(
        shell: Shell,
        location: TabLocation,
        (appearance, interface): (&Appearance, &InterfacePreferences),
        observer: Option<benchmark::PaintObserver>,
        preferences_path: Option<&Path>,
        projects: &Projects,
        cx: &mut Context<Self>,
    ) -> Tab {
        let program = shell.0.agent_program().unwrap_or(TabProgram::Shell);
        let view = cx.new(|cx| {
            let mut view = TerminalView::new(
                shell,
                appearance.clone(),
                interface.clone(),
                cx,
                observer,
                preferences_path.map(Path::to_owned),
            );
            if let Some(root) = &location.project {
                view.project = Some(ProjectScope {
                    root: root.clone(),
                    appearance: projects.appearance(root),
                });
            }
            view.reload_appearance(cx);
            if program == TabProgram::Shell
                && let Some(agent) = location.agent
            {
                view.status = Some(format!(
                    "Could not restart {}. The saved conversation is retained.",
                    agent.program.label()
                ));
            }
            view
        });
        Tab {
            view,
            location,
            program,
        }
    }

    fn cancel_preview(&self, cx: &mut Context<Self>) {
        if let Some(terminal) = self.active() {
            terminal.update(cx, TerminalView::cancel_settings);
        }
    }

    fn select_tab(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.tabs.active_id();
        if previous != Some(id) {
            self.cancel_preview(cx);
        }
        if self.tabs.select(id) {
            self.sidebar_selection = None;
            if !self.layout.contains(id)
                && let Some(previous) = previous
            {
                self.layout.place(previous, id, None);
            }
            self.reveal_terminal(id);
            self.recent.visit(id);
            self.focus_active(window, cx);
        }
    }

    fn close_tab(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.release_auxiliary(id, cx);
        let was_active = self.tabs.active_id() == Some(id);
        if let Some((_, tab)) =
            self.tabs.entries().iter().find(|(key, _)| *key == id)
        {
            self.recent.close(id, tab.snapshot(cx));
        }
        if self.tabs.remove(id) {
            if let Some(status) = &mut self.status_bar {
                status.remove(id);
            }
            self.session_titles.remove(&id);
            let layout = self.layout.without(id);
            if self.active().is_none() {
                self.save_before_close(window, cx);
                window.remove_window();
            } else {
                let fallback =
                    self.tabs.active_id().expect("terminal remains open");
                self.layout = layout.unwrap_or(Pane::Terminal(fallback));
                if was_active {
                    let id = self.layout.ids().next().expect("a pane remains");
                    if !self.layout.contains(fallback) {
                        self.tabs.select(id);
                    }
                    if let Some(active) = self.tabs.active_id() {
                        self.recent.visit(active);
                        self.reveal_terminal(active);
                    }
                    self.focus_active(window, cx);
                } else {
                    cx.notify();
                }
            }
        }
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.visit_active(cx);
        self.sync_theme(window, cx);
        if let Some(terminal) = self.active() {
            terminal.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    fn visit_active(&self, cx: &mut Context<Self>) {
        if let Some(terminal) = self.active()
            && terminal.read(cx).agent_badge() == Some(Badge::ResponseReady)
        {
            terminal.update(cx, |view, _| {
                if let Some(activity) = &mut view.activity {
                    activity.visit(std::time::Instant::now());
                }
            });
            cx.notify();
        }
    }

    fn shortcuts(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if self.handle_dialog_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let modifiers = &stroke.modifiers;
        if self.shell_directory.is_none()
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        if self.focus_auxiliary_in_direction(stroke, window, cx) {
            cx.stop_propagation();
            return;
        }
        if let Some(action) = std::iter::once(Action::QuickActions)
            .chain(Action::SEARCHABLE.iter().copied())
            .filter(|action| {
                !matches!(
                    action,
                    Action::Settings
                        | Action::ProjectSettings
                        | Action::LargerText
                        | Action::CopyMode
                        | Action::CopySelection
                        | Action::Paste
                        | Action::Quit
                )
            })
            .find(|action| {
                action.matches(stroke)
                    && (action.reserves_workspace_key()
                        || self.action_available(*action, cx))
            })
        {
            if !event.is_held
                || matches!(
                    action,
                    Action::NextSidebarTerminal
                        | Action::PreviousSidebarTerminal
                )
            {
                self.run_action(action, window, cx);
            }
            cx.stop_propagation();
        } else if self.sidebar_shortcut(event, window, cx)
            || self.sidebar_selection.is_some()
        {
            cx.stop_propagation();
        }
    }
}

fn with_provider_icon(
    element: Stateful<Div>,
    program: TabProgram,
    badge: Option<TabBadge>,
    size: Pixels,
    colors: super::UiColors,
) -> Stateful<Div> {
    let (path, color) = match program {
        TabProgram::Shell => return element,
        TabProgram::Codex => (icons::CODEX, 0xb1_a7_ff),
        TabProgram::Claude => (icons::CLAUDE, 0xed_a4_84),
    };
    let provider = program.label();
    element
        .child(tab_icon(
            path,
            crate::terminal::readable_text(color, colors.selected),
            size,
        ))
        .tooltip(move |_, cx| {
            let label = badge.map_or_else(
                || provider.to_owned(),
                |badge| format!("{provider} · {}", badge.label),
            );
            cx.new(|_| Tooltip(label)).into()
        })
}

fn tab_icon(path: &'static str, color: u32, size: Pixels) -> Svg {
    svg()
        .path(path)
        .size(size)
        .flex_none()
        .text_color(rgb(color))
}

#[derive(Clone, Copy)]
struct TabBadge {
    label: &'static str,
    icon: &'static str,
    color: u32,
}

impl TabBadge {
    fn render(self, size: Pixels, colors: super::UiColors) -> gpui::AnyElement {
        let color = crate::terminal::readable_text(self.color, colors.selected);
        let icon = tab_icon(self.icon, color, size);
        if self.icon == icons::WORKING {
            icon.with_animation(
                "working-spinner",
                Animation::new(Duration::from_millis(1200)).repeat(),
                |icon, phase| {
                    icon.with_transformation(Transformation::rotate(radians(
                        std::f32::consts::TAU * phase,
                    )))
                },
            )
            .into_any_element()
        } else {
            icon.into_any_element()
        }
    }
}

impl From<Badge> for TabBadge {
    fn from(badge: Badge) -> Self {
        let (label, icon, color) = match badge {
            Badge::Working => ("Working", icons::WORKING, 0xc4_ab_e9),
            Badge::ResponseReady => {
                ("Response ready", icons::RESPONSE_READY, 0x94_e2_d5)
            }
            Badge::NeedsInput => {
                ("Needs input", icons::NEEDS_INPUT, 0xfa_b3_87)
            }
        };
        Self { label, icon, color }
    }
}

fn load_title_icon(
    window: &Window,
    cx: &gpui::App,
) -> Option<Arc<gpui::RenderImage>> {
    if !matches!(window.window_decorations(), Decorations::Client { .. }) {
        return None;
    }
    // Load before the first paint so it appears even before activation.
    gpui::Image::from_bytes(gpui::ImageFormat::Png, icons::KEYBRED.to_vec())
        .to_image_data(cx.svg_renderer())
        .inspect_err(|error| eprintln!("load Keybred icon: {error}"))
        .ok()
}

fn default_interface_family(
    system: &gpui::TextSystem,
) -> Option<gpui::SharedString> {
    let default = system.resolve_font(&gpui::TextStyle::default().font());
    let preferred = system.get_font_for_id(default).map(|font| font.family);
    // Some platform fallback families resolve every weight to the same face.
    preferred
        .iter()
        .cloned()
        .chain(
            ["DejaVu Sans", "Noto Sans", "Arial"].map(gpui::SharedString::from),
        )
        .find(|family| {
            let mut font = gpui::font(family.clone());
            let regular = system.resolve_font(&font);
            font.weight = gpui::FontWeight::BOLD;
            let bold = system.resolve_font(&font);
            font.weight = gpui::FontWeight::NORMAL;
            font.style = gpui::FontStyle::Italic;
            let italic = system.resolve_font(&font);
            regular != bold && regular != italic
        })
        .or(preferred)
}

impl Render for TerminalWindow {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let client =
            matches!(window.window_decorations(), Decorations::Client { .. });
        if client {
            window.set_client_inset(px(RESIZE_BORDER));
        }
        let interface = self.interface_style(cx).clone();
        let text_size = interface.pixels();
        let font_family = interface
            .family
            .map(Into::into)
            .or_else(|| self.default_interface_family.clone());
        let settings = self
            .focused_auxiliary_shell(window, cx)
            .or_else(|| self.active().cloned())
            .and_then(|terminal| {
                terminal.update(cx, |terminal, cx| terminal.render_settings(cx))
            });
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(colors.background))
            .text_size(text_size)
            .when_some(font_family, Styled::font_family)
            .when(client, |div| div.p(px(RESIZE_BORDER)))
            .capture_key_down(cx.listener(Self::shortcuts))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(
                    move |view, event: &gpui::MouseDownEvent, window, cx| {
                        if client {
                            let bounds = window.viewport_size();
                            if let Some(edge) = resize_edge(
                                event.position.x.into(),
                                event.position.y.into(),
                                bounds.width.into(),
                                bounds.height.into(),
                                RESIZE_BORDER,
                            ) {
                                window.start_window_resize(native_edge(edge));
                                cx.stop_propagation();
                                return;
                            }
                        }
                        if let Some(terminal) = view.active() {
                            terminal.read(cx).focus.clone().focus(window, cx);
                        }
                    },
                ),
            )
            .children(client.then(|| {
                let view = cx.weak_entity();
                titlebar(
                    self.label,
                    self.title_icon.clone(),
                    text_size,
                    colors,
                    settings::action_button(
                        cx,
                        "open-settings",
                        "Settings",
                        Action::Settings,
                    )
                    .on_click(cx.listener(Self::open_titlebar_settings)),
                    chrome_button(colors, "close", "×", move |window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.save_before_close(window, cx);
                        });
                        window.remove_window();
                    }),
                )
            }))
            .child(self.render_work_area(window, cx))
            .children(
                self.status_bar
                    .as_ref()
                    .map(|bar| bar.render(self, text_size, colors)),
            )
            .children(settings)
            .children(self.render_dialogs(window, cx))
    }
}
