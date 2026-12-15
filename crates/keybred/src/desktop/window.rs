//! Window chrome, tab selection, and ownership of live terminal views.

use std::path::{Path, PathBuf};
use std::sync::Arc;

mod project_picker;
mod quit;
mod recent;
mod session_picker;
mod status_bar;

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, Decorations, Div, Entity, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    ScrollHandle, Stateful, StatefulInteractiveElement, Styled, Window, div,
    px, rgb, svg, transparent_black,
};

use crate::agent_session::AgentSession;
use crate::preferences::InterfacePreferences;
use crate::presentation::resize_edge;
use crate::projects::{Projects, project_name, project_store};
use crate::session::{Session, TabLaunch, TabProgram};
use crate::terminal::{mix_color, readable_text};
use crate::workspace::{
    RecentTerminals, TabLocation, Workspace, workspace_path,
};

use super::icons;
use super::tabs::Tabs;
use super::window_placement::WindowPlacement;
use super::{
    Appearance, Badge, InitialTabs, ProjectScope, RESIZE_BORDER, Shell,
    TerminalEvent, TerminalView, WindowProfile, benchmark, chrome_button,
    native_edge, settings, titlebar, ui_colors,
};
use project_picker::ProjectPicker;
use quit::QuitDialog;
use recent::RecentDialog;
use session_picker::SessionPicker;
use status_bar::StatusBar;

struct Tab {
    view: Entity<TerminalView>,
    location: TabLocation,
    program: TabProgram,
}

impl Tab {
    fn agent_session(&self, cx: &gpui::App) -> Option<AgentSession> {
        let terminal = self.view.read(cx);
        let mut agent =
            terminal.session.agent_session().or(self.location.agent)?;
        if agent.program == TabProgram::Codex
            && let Some(activity) = &terminal.activity
        {
            agent.id = activity.codex_session_id(agent.id);
        }
        Some(agent)
    }

    fn snapshot(&self, cx: &gpui::App) -> TabLocation {
        let mut location = self.location.clone();
        location.agent = self.agent_session(cx);
        if location.agent.is_none()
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
    tab_scroll: ScrollHandle,
    appearance: Appearance,
    interface: InterfacePreferences,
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
    status_bar: Option<StatusBar>,
}

impl TerminalWindow {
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
            ..
        } = profile;
        cx.set_global(super::UiColors::resolve(
            interface.theme,
            window.appearance(),
        ));
        let view = cx.weak_entity();
        window
            .observe_window_appearance(move |window, cx| {
                let _ = view.update(cx, |view, cx| view.sync_theme(window, cx));
            })
            .detach();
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
        for (id, tab) in tabs.entries() {
            Self::observe(*id, &tab.view, window, cx);
        }
        cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active() {
                view.visit_active(cx);
            }
        })
        .detach();
        if let Some(tab) = tabs.active() {
            tab.view.read(cx).focus.focus(window);
        }
        let tab_scroll = ScrollHandle::new();
        tab_scroll.scroll_to_item(tabs.active_index());
        // Make the icon available for the first paint, even before activation.
        let title_icon =
            matches!(window.window_decorations(), Decorations::Client { .. })
                .then(|| {
                    gpui::Image::from_bytes(
                        gpui::ImageFormat::Png,
                        icons::KEYBRED.to_vec(),
                    )
                    .to_image_data(cx.svg_renderer())
                    .inspect_err(|error| {
                        eprintln!("load Keybred icon: {error}");
                    })
                    .ok()
                })
                .flatten();
        Self {
            tabs,
            tab_scroll,
            appearance,
            interface,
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
            status_bar: observer.is_none().then(|| StatusBar::new(cx)),
        }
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
        if let Err(error) = self.save_workspace(cx) {
            eprintln!("save workspace: {error}");
        }
    }

    fn save_workspace(&self, cx: &gpui::App) -> std::io::Result<()> {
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
        }
        .save(&path)
    }

    pub(super) fn active(&self) -> Option<&Entity<TerminalView>> {
        self.tabs.active().map(|tab| &tab.view)
    }

    fn interface_style<'a>(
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
        for (_, tab) in self.tabs.entries() {
            tab.view.update(cx, |terminal, cx| {
                terminal.apply_theme(colors.scheme);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn observe(
        id: usize,
        terminal: &Entity<TerminalView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(terminal, window, move |view, _, event, window, cx| {
            match event {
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
                    for (_, tab) in view.tabs.entries() {
                        tab.view.update(cx, |terminal, cx| {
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
                    for (_, tab) in view.tabs.entries() {
                        if tab.location.project.as_ref() == Some(root) {
                            tab.view.update(cx, |terminal, cx| {
                                if let Some(project) = &mut terminal.project {
                                    project.appearance = appearance.clone();
                                    terminal.reload_appearance(cx);
                                }
                            });
                        }
                    }
                    cx.notify();
                }
            }
        })
        .detach();
    }

    fn start_tab(
        &mut self,
        location: TabLocation,
        program: TabProgram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), crate::session::SessionError> {
        let shell =
            Session::start_tab(TabLaunch::New(program), &location.directory)?;
        self.attach_tab(shell, location, window, cx);
        Ok(())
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
        let id = self.tabs.push(tab);
        self.recent.visit(id);
        Self::observe(id, &terminal, window, cx);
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
        if self.tabs.active_id() != Some(id) {
            self.cancel_preview(cx);
        }
        if self.tabs.select(id) {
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
        let was_active = self.tabs.active_id() == Some(id);
        if let Some((_, tab)) =
            self.tabs.entries().iter().find(|(key, _)| *key == id)
        {
            self.recent.close(id, tab.snapshot(cx));
        }
        if self.tabs.remove(id) {
            if self.active().is_none() {
                self.save_before_close(window, cx);
                window.remove_window();
            } else if was_active {
                self.focus_active(window, cx);
            } else {
                cx.notify();
            }
        }
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.visit_active(cx);
        self.sync_theme(window, cx);
        if let Some(terminal) = self.active() {
            terminal.read(cx).focus.focus(window);
            self.tab_scroll.scroll_to_item(self.tabs.active_index());
        }
        cx.notify();
    }

    fn visit_active(&self, cx: &mut Context<Self>) {
        if let Some(terminal) = self.active()
            && terminal.read(cx).agent_badge() == Some(Badge::ResponseReady)
        {
            terminal.update(cx, |view, _| {
                if let Some(activity) = &mut view.activity {
                    activity.visit();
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
        if self.session_picker.is_some() {
            self.session_picker_key(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.recent_dialog.is_some() {
            self.recent_key(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.handle_quit_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.project_picker.is_some() {
            self.project_picker_key(stroke, window, cx);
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
        match (
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            stroke.key.as_str(),
        ) {
            (true, false, false, "," | "comma") => {
                if !event.is_held {
                    self.open_recent(cx);
                }
            }
            (true, false, true, "t") => {
                if !event.is_held {
                    self.open_project_picker(window, cx);
                }
            }
            (true, true, true, "t") => {
                if !event.is_held {
                    self.open_session_picker(cx);
                }
            }
            (true, false, true, "w") => {
                if !event.is_held
                    && let Some(id) = self.tabs.active_id()
                {
                    self.close_tab(id, window, cx);
                }
            }
            (true, false, backwards, "tab") => {
                let Some(id) = self.tabs.adjacent(!backwards) else {
                    return;
                };
                self.select_tab(id, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tab_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let colors = ui_colors(cx);
        let text_size = self.interface_style(cx).pixels();
        div()
            .w_full()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .py(px(3.))
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .text_size(text_size - px(1.))
            .child(
                div()
                    .id("terminal-tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(self.tabs.entries().iter().map(|(id, tab)| {
                        self.tab_item(*id, tab, text_size, cx)
                    })),
            )
            .child(settings::button(cx, "new-terminal", "+").on_click(
                cx.listener(|view, _, window, cx| {
                    view.open_project_picker(window, cx);
                }),
            ))
    }

    fn tab_item(
        &self,
        id: usize,
        tab: &Tab,
        text_size: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let selected = self.tabs.active_id() == Some(id);
        let icon_size = text_size.max(px(12.)).min(px(22.));
        let label = tab.location.project.as_deref().map_or_else(
            || format!("Terminal {id}"),
            |directory| project_name(directory).into_owned(),
        );
        let terminal = tab.view.read(cx);
        let badge = terminal.agent_badge().map(TabBadge::from);
        let accent = terminal
            .project
            .as_ref()
            .map(|project| project.appearance.color.rgb());
        let base = if selected {
            colors.subtle
        } else {
            colors.panel
        };
        let tab_color = accent.map_or(base, |color| mix_color(base, color, 14));
        div()
            .id(("terminal-tab", id))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(text_size + px(15.))
            .pl(px(10.))
            .pr(px(2.))
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(tab_color))
            .border_2()
            .border_color(if selected {
                rgb(colors.accent).into()
            } else {
                transparent_black()
            })
            .hover(|style| {
                style.bg(rgb(mix_color(tab_color, colors.foreground, 8)))
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                view.select_tab(id, window, cx);
            }))
            .map(|tab_element| {
                with_provider_icon(
                    tab_element,
                    tab.program,
                    badge,
                    icon_size,
                    colors,
                )
            })
            .child(div().max_w(px(180.)).truncate().child(label))
            .children(accent.map(|accent| {
                project_tab_stripe(colors.project_border(accent))
            }))
            .children(badge.map(|badge| {
                let accent = if badge.icon == icons::NEEDS_INPUT {
                    colors.attention
                } else {
                    badge.color
                };
                tab_icon(
                    badge.icon,
                    readable_text(accent, tab_color),
                    icon_size,
                )
            }))
            .child(Self::close_tab_button(id, cx))
    }

    fn close_tab_button(id: usize, cx: &Context<Self>) -> impl IntoElement {
        settings::button(cx, ("close-terminal", id), "×").on_click(cx.listener(
            move |view, _, window, cx| {
                view.close_tab(id, window, cx);
                cx.stop_propagation();
            },
        ))
    }
}

fn project_tab_stripe(color: u32) -> impl IntoElement {
    div()
        .absolute()
        .left(px(5.))
        .right(px(5.))
        .bottom(px(1.))
        .h(px(2.))
        .rounded_md()
        .bg(rgb(color))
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
            cx.new(|_| TabTooltip(label)).into()
        })
}

fn tab_icon(path: &'static str, color: u32, size: Pixels) -> impl IntoElement {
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

struct TabTooltip(String);

impl Render for TabTooltip {
    fn render(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded_md()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .child(self.0.clone())
    }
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
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(colors.background))
            .text_size(interface.pixels())
            .when_some(interface.family.clone(), |div, family| {
                div.font_family(family)
            })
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
                            terminal.read(cx).focus.focus(window);
                        }
                    },
                ),
            )
            .children(client.then(|| {
                let view = cx.weak_entity();
                titlebar(
                    self.label,
                    self.title_icon.clone(),
                    interface.pixels(),
                    colors,
                    settings::button(cx, "open-settings", "Settings").on_click(
                        cx.listener(|view, _, _, cx| {
                            if let Some(terminal) = view.active() {
                                terminal
                                    .update(cx, TerminalView::open_settings);
                            }
                        }),
                    ),
                    chrome_button(colors, "close", "×", move |window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.save_before_close(window, cx);
                        });
                        window.remove_window();
                    }),
                )
            }))
            .children(self.shell_directory.is_some().then(|| self.tab_bar(cx)))
            .children(self.active().cloned())
            .children(self.status_bar.as_ref().map(|bar| {
                bar.render(self.tabs.active_id(), interface.pixels(), colors)
            }))
            .children(self.render_project_picker(cx))
            .children(self.render_recent(cx))
            .children(self.render_session_picker(cx))
            .children(self.render_quit_dialog(cx))
    }
}
