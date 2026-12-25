//! GPUI window and terminal drawing; native behavior needs desktop tests.

#![allow(clippy::cast_precision_loss)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use alacritty_terminal::vi_mode::ViMotion;

mod actions;
pub mod benchmark;
mod colors;
mod dialog;
mod icons;
mod settings;
mod status_data;
mod tabs;
mod window;
mod window_placement;
mod window_state;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Application, AsyncApp, Bounds, ClipboardItem, Context,
    Div, EventEmitter, FocusHandle, Font, FontStyle, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, Render, ResizeEdge, ScrollEvent, ShapedLine,
    StatefulInteractiveElement, Styled, Task, TextRun, TitlebarOptions,
    UnderlineStyle, WeakEntity, Window, WindowBounds, WindowDecorations,
    WindowOptions, canvas, div, fill, img, point, px, rgb, size,
};

use self::colors::{UiColors, ui_colors};
use self::window::TerminalWindow;
use self::window_placement::WindowPlacement;
use self::window_state::MIN_WINDOW_SIZE;
use crate::agent_activity::{AgentActivity, Badge};
use crate::pane_layout::Pane;
use crate::preferences::{
    DEFAULT_LINE_HEIGHT, InterfacePreferences, LineHeight, RowMetrics,
    TerminalPreferences, adjust_line_height, adjust_size,
};
use crate::presentation::{RowPlan, TextSpan, WindowEdge};
use crate::projects::{ProjectAppearance, ProjectColor, ProjectFont};
use crate::session::{Output, Session, SessionError, TabLaunch, TabProgram};
use crate::terminal::{
    CellSnapshot, ColorScheme, CopyMode, Frame, InputAction, Key,
    TerminalModel, TerminalTheme, encode_key, grid_dimensions, input_action,
};
use crate::workspace::{
    RecentTerminals, SidebarState, TabLocation, Workspace, workspace_path,
};

const RESIZE_BORDER: f32 = 6.;
const TERMINAL_PADDING: f32 = 8.;

#[derive(Clone, PartialEq, Eq)]
struct Appearance {
    font: Font,
    size: u16,
    line_height: u16,
}

impl Appearance {
    fn new(
        font: Font,
        size: u16,
        line_height: LineHeight,
        system: &gpui::TextSystem,
    ) -> Self {
        let mut appearance = Self {
            font,
            size,
            line_height: DEFAULT_LINE_HEIGHT,
        };
        appearance.line_height =
            appearance.row_metrics(system).multiplier(line_height);
        appearance
    }

    fn pixels(&self) -> Pixels {
        px(f32::from(self.size))
    }

    fn row_metrics(&self, system: &gpui::TextSystem) -> RowMetrics {
        let id = system.resolve_font(&self.font);
        let font_size = self.pixels();
        RowMetrics::new(
            font_size.into(),
            system.ascent(id, font_size).into(),
            system.descent(id, font_size).into(),
        )
    }

    fn row_height(&self, system: &gpui::TextSystem) -> Pixels {
        px(self.row_metrics(system).height(self.line_height))
    }

    fn with_project_font(
        &self,
        font: &ProjectFont,
        system: &gpui::TextSystem,
    ) -> Self {
        Self {
            font: settings::fixed_width_font(system, &font.family)
                .unwrap_or_else(|| self.font.clone()),
            size: adjust_size(font.size, 0),
            line_height: adjust_line_height(font.line_height, 0),
        }
    }

    fn project_font(&self) -> ProjectFont {
        ProjectFont {
            family: self.font.family.to_string(),
            size: self.size,
            line_height: self.line_height,
        }
    }
}

/// Failures starting the native terminal window.
#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    /// The shell or PTY could not be opened.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// The desktop window could not be created.
    #[error("open terminal window: {0}")]
    Window(String),
    /// An installed fixed-width font could not be resolved.
    #[error(
        "no usable monospace font found; install DejaVu Sans Mono or Consolas"
    )]
    Font,
    /// The performance benchmark did not complete.
    #[error("desktop benchmark: {0}")]
    Benchmark(String),
}

/// Restore the saved terminal tabs, then run until the window closes.
pub fn launch(directory: &Path) -> Result<(), DesktopError> {
    launch_profile(directory, "keybred", "Keybred")
}

/// Run Keybred with the workspace reserved for daily development.
pub fn launch_daily(directory: &Path) -> Result<(), DesktopError> {
    launch_profile(directory, "keybred-daily", "Keybred Daily")
}

fn launch_profile(
    directory: &Path,
    profile: &'static str,
    label: &'static str,
) -> Result<(), DesktopError> {
    let application = gpui_platform::application();
    let path = settings::preferences_path(profile);
    let preferences = path
        .as_deref()
        .map_or_else(
            || Ok(TerminalPreferences::default()),
            TerminalPreferences::load,
        )
        .unwrap_or_else(|error| {
            eprintln!("read terminal settings: {error}");
            TerminalPreferences::default()
        });
    let system = application.text_system();
    let names = system.all_font_names();
    let mut interface = preferences.interface;
    interface.family = interface.family.filter(|family| names.contains(family));
    let font = preferences
        .family
        .as_deref()
        .into_iter()
        .chain(["Fira Code"])
        .filter(|family| names.iter().any(|name| name == family))
        .find_map(|family| settings::fixed_width_font(&system, family))
        .map_or_else(|| terminal_font(&system), Ok)?;
    let appearance = Appearance::new(
        font,
        preferences.size,
        preferences.line_height,
        &system,
    );
    let restored = path.as_deref().map(workspace_path).map_or_else(
        Workspace::default,
        |path| {
            Workspace::load(&path).unwrap_or_else(|error| {
                eprintln!("read workspace: {error}");
                Workspace::default()
            })
        },
    );
    let initial = InitialTabs::restore(restored, directory)?;
    run_session(
        application,
        appearance,
        initial,
        None,
        WindowProfile {
            label,
            app_id: Some(profile),
            preferences_path: path,
            interface,
        },
        Some(directory.to_owned()),
    )
}

type Shell = (Session, flume::Receiver<Output>);

struct InitialTabs {
    tabs: Vec<(Shell, TabLocation)>,
    launch_errors: BTreeMap<usize, String>,
    active: usize,
    recent: RecentTerminals,
    layout: Pane,
    sidebar: SidebarState,
    auxiliary: BTreeMap<usize, crate::workspace::AuxiliaryState>,
}

impl InitialTabs {
    fn single(shell: Shell, location: TabLocation) -> Self {
        Self {
            tabs: vec![(shell, location)],
            launch_errors: BTreeMap::new(),
            active: 0,
            recent: RecentTerminals::restore(Vec::new(), &[Some(1)], 1),
            layout: Pane::Terminal(1),
            sidebar: SidebarState::default(),
            auxiliary: BTreeMap::new(),
        }
    }

    fn restore(
        workspace: Workspace,
        directory: &Path,
    ) -> Result<Self, SessionError> {
        let mut tabs = Vec::new();
        let mut launch_errors = BTreeMap::new();
        let mut active = 0;
        let mut restored_ids = vec![None; workspace.tabs.len()];
        let deadline = Session::environment_deadline();
        for (index, mut location) in workspace.tabs.into_iter().enumerate() {
            location.directory = location.resolve(directory);
            let shell = if location.bombyx.is_some() {
                Session::waiting_bombyx(&location.directory)
            } else if let Some(agent) = location.agent {
                Session::start_tab_before(
                    TabLaunch::Resume(agent),
                    &location.directory,
                    deadline,
                )
                .or_else(|error| {
                    eprintln!("restore {} tab: {error}", agent.program.label());
                    let shell = start_shell(&location.directory)?;
                    launch_errors.insert(tabs.len(), format!(
                        "Could not restart {}: {error} The saved conversation is retained.",
                        agent.program.label()
                    ));
                    Ok(shell)
                })
            } else {
                start_shell(&location.directory)
            };
            match shell {
                Ok(shell) => {
                    if index <= workspace.active {
                        active = tabs.len();
                    }
                    tabs.push((shell, location));
                    restored_ids[index] = Some(tabs.len());
                }
                Err(error) => eprintln!(
                    "restore tab in {}: {error}",
                    location.directory.display()
                ),
            }
        }
        if tabs.is_empty() {
            let mut initial = Self::single(
                start_shell(directory)?,
                TabLocation {
                    directory: directory.to_owned(),
                    ..Default::default()
                },
            );
            initial.recent =
                RecentTerminals::restore(workspace.recent, &restored_ids, 1);
            initial.sidebar = workspace.sidebar;
            Ok(initial)
        } else {
            let mut seen = std::collections::HashSet::new();
            let layout = workspace
                .layout
                .as_ref()
                .and_then(|layout| {
                    layout.remap(&mut |index| {
                        restored_ids
                            .get(index)
                            .copied()
                            .flatten()
                            .filter(|id| seen.insert(*id))
                    })
                })
                .unwrap_or(Pane::Terminal(active + 1));
            if !layout.contains(active + 1)
                && let Some(id) = layout.ids().next()
            {
                active = id - 1;
            }
            let recent = RecentTerminals::restore(
                workspace.recent,
                &restored_ids,
                active + 1,
            );
            Ok(Self {
                tabs,
                launch_errors,
                active,
                recent,
                layout,
                sidebar: workspace.sidebar,
                auxiliary: crate::workspace::AuxiliaryState::remap(
                    workspace.transcripts,
                    workspace.auxiliary,
                    &restored_ids,
                ),
            })
        }
    }
}

fn start_shell(directory: &Path) -> Result<Shell, SessionError> {
    Session::start_tab(TabLaunch::New(TabProgram::Shell), directory)
}

struct WindowProfile {
    label: &'static str,
    app_id: Option<&'static str>,
    preferences_path: Option<PathBuf>,
    interface: InterfacePreferences,
}

impl InterfacePreferences {
    fn pixels(&self) -> Pixels {
        px(f32::from(self.size))
    }
}

fn run_session(
    application: Application,
    appearance: Appearance,
    initial: InitialTabs,
    benchmark: Option<benchmark::Run>,
    profile: WindowProfile,
    shell_directory: Option<PathBuf>,
) -> Result<(), DesktopError> {
    let error = Rc::new(RefCell::new(None));
    let window_error = error.clone();
    let application = application
        .with_assets(icons::Icons)
        .with_quit_mode(gpui::QuitMode::Explicit);
    application.run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            // Let the native close callback finish before quitting the platform.
            cx.spawn(async |cx| {
                cx.update(|cx| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                });
            })
            .detach();
        })
        .detach();
        let placement = profile.preferences_path.as_ref().map(|path| {
            WindowPlacement::open(path.with_file_name("window.conf"), cx)
        });
        let bounds = placement.as_ref().map_or_else(
            || WindowBounds::centered(None, size(px(1000.), px(640.)), cx),
            WindowPlacement::bounds,
        );
        let remember_window = placement.is_some();
        let label = profile.label;
        let observer = benchmark.as_ref().map(benchmark::Run::observer);
        let open = cx.open_window(
            WindowOptions {
                app_id: profile.app_id.map(str::to_owned),
                window_bounds: Some(bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some(label.into()),
                    ..TitlebarOptions::default()
                }),
                window_min_size: Some(MIN_WINDOW_SIZE),
                window_decorations: Some(
                    if cx.compositor_name() == "Wayland" {
                        WindowDecorations::Client
                    } else {
                        WindowDecorations::Server
                    },
                ),
                ..WindowOptions::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| {
                    TerminalWindow::new(
                        initial,
                        appearance,
                        observer.as_ref(),
                        profile,
                        shell_directory,
                        window,
                        cx,
                    )
                });
                if let Some(placement) = placement {
                    view.update(cx, |view, cx| {
                        view.track_placement(placement, window, cx);
                    });
                }
                view
            },
        );
        cx.spawn(async move |cx| {
            let result = open.await;
            cx.update(|cx| match result {
                Ok(window) => {
                    if remember_window {
                        cx.on_app_quit(move |cx| {
                            let _ = window.update(cx, |view, window, cx| {
                                view.save_before_close(window, cx);
                            });
                            std::future::ready(())
                        })
                        .detach();
                    }
                    if let Some(benchmark) = benchmark {
                        let _ = window.update(cx, |_, window, _| {
                            window.set_window_title(label);
                        });
                        benchmark.start(window, cx);
                    }
                    cx.activate(true);
                }
                Err(failure) => {
                    *window_error.borrow_mut() = Some(failure.to_string());
                    cx.quit();
                }
            });
        })
        .detach();
    });
    let result = error.borrow_mut().take();
    result.map_or(Ok(()), |error| Err(DesktopError::Window(error)))
}

struct TerminalView {
    model: Rc<RefCell<TerminalModel>>,
    session: Rc<Session>,
    dimensions: Rc<Cell<(u16, u16)>>,
    focus: FocusHandle,
    status: Option<String>,
    activity: Option<AgentActivity>,
    settings: Option<settings::Panel>,
    global_appearance: Appearance,
    interface: InterfacePreferences,
    project: Option<ProjectScope>,
    preferences_path: Option<PathBuf>,
    paint_cache: Rc<RefCell<PaintCache>>,
    hover_position: Option<gpui::Point<Pixels>>,
    link_hover: bool,
    mouse_selecting: bool,
    _reader: Task<()>,
}

struct ProjectScope {
    root: PathBuf,
    appearance: ProjectAppearance,
}

enum TerminalEvent {
    Closed,
    ActivityChanged,
    AppearanceSaved(Appearance, InterfacePreferences),
    InterfacePreviewChanged,
    ProjectAppearanceSaved(PathBuf, ProjectAppearance),
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl TerminalView {
    fn new(
        (session, output): Shell,
        appearance: Appearance,
        interface: InterfacePreferences,
        cx: &mut Context<Self>,
        observer: Option<benchmark::PaintObserver>,
        preferences_path: Option<PathBuf>,
    ) -> Self {
        let focus = cx.focus_handle();
        let executor = cx.background_executor().clone();
        let reader =
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                while let Ok(first) = output.recv_async().await {
                    let mut batch = vec![first];
                    // Bound parsing work and notify once per batch of reads.
                    while batch.len() < 8 {
                        let Ok(next) = output.try_recv() else {
                            break;
                        };
                        batch.push(next);
                    }
                    let updated = this.update(cx, |view, cx| {
                        let badge = view.agent_badge();
                        for output in batch {
                            match output {
                                Output::Bytes(bytes) => {
                                    if let Some(activity) = &mut view.activity {
                                        activity.feed(&bytes);
                                    }
                                    view.model.borrow_mut().feed(&bytes);
                                }
                                Output::Error(error) => {
                                    eprintln!("terminal I/O: {error}");
                                    view.status = Some(error);
                                }
                                Output::Closed => {
                                    if view.session.agent_program().is_some() && !view.session.is_bombyx() {
                                        if let Some(activity) = &mut view.activity {
                                            activity.reset();
                                        }
                                        cx.emit(TerminalEvent::ActivityChanged);
                                        let action = actions::Action::RestartAgent;
                                        view.status = Some(format!(
                                            "The agent exited. Use {} ({}) to restart it.",
                                            action.title(), action.shortcut(),
                                        ));
                                        cx.notify();
                                    } else {
                                        cx.emit(TerminalEvent::Closed);
                                    }
                                    return false;
                                }
                            }
                        }
                        let reply = view.model.borrow().take_responses();
                        if !reply.is_empty() {
                            view.send(&reply);
                        }
                        if badge != view.agent_badge() {
                            cx.emit(TerminalEvent::ActivityChanged);
                        }
                        cx.notify();
                        true
                    });
                    if !matches!(updated, Ok(true)) {
                        break;
                    }
                    // A continuously ready PTY must yield to input and paint.
                    if !output.is_empty() {
                        executor.timer(Duration::from_millis(1)).await;
                    }
                }
            });
        Self {
            model: Rc::new(RefCell::new(TerminalModel::new(80, 24))),
            activity: session.agent_program().map(AgentActivity::new),
            session: Rc::new(session),
            dimensions: Rc::new(Cell::new((80, 24))),
            focus,
            status: None,
            settings: None,
            global_appearance: appearance.clone(),
            interface,
            project: None,
            preferences_path,
            paint_cache: Rc::new(RefCell::new(PaintCache {
                observer,
                appearance,
                frame: Frame {
                    columns: 0,
                    rows: 0,
                    cells: Vec::new(),
                    cursor: None,
                },
                rows: Vec::new(),
                background: None,
                metrics: None,
                bounds: None,
            })),
            _reader: reader,
            hover_position: None,
            link_hover: false,
            mouse_selecting: false,
        }
    }

    fn agent_badge(&self) -> Option<Badge> {
        self.activity.as_ref().and_then(AgentActivity::badge)
    }

    fn reload_appearance(&mut self, cx: &mut Context<Self>) {
        let project = self.project.as_ref().map(|project| &project.appearance);
        let appearance = project
            .and_then(|project| project.font.as_ref())
            .map_or_else(
                || self.global_appearance.clone(),
                |font| {
                    self.global_appearance
                        .with_project_font(font, cx.text_system())
                },
            );
        self.apply_theme(ui_colors(cx).scheme);
        self.paint_cache.borrow_mut().set_appearance(appearance);
        cx.notify();
    }

    fn apply_theme(&self, scheme: ColorScheme) {
        let color = self
            .settings
            .as_ref()
            .and_then(settings::Panel::project_color)
            .or_else(|| {
                self.project
                    .as_ref()
                    .map(|project| project.appearance.color)
            });
        let theme = TerminalTheme::new(scheme, color.map(ProjectColor::rgb));
        let mut model = self.model.borrow_mut();
        if model.theme != theme {
            model.theme = theme;
            self.paint_cache.borrow_mut().rows.clear();
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.status = self
            .session
            .write(bytes)
            .err()
            .map(|error| error.to_string());
    }

    fn terminal_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = event.modifiers;
        if mods.control
            && !mods.alt
            && !mods.shift
            && !mods.platform
            && let Some(url) = self.terminal_link(event.position)
        {
            cx.open_url(&url);
            cx.stop_propagation();
            return;
        }
        self.mouse_selecting = false;
        if mods.control
            || mods.alt
            || mods.shift
            || mods.platform
            || self.settings.is_some()
        {
            return;
        }
        if let Some((column, row, side)) =
            self.pointer_cell(event.position, false)
        {
            self.model
                .borrow_mut()
                .start_mouse_selection(column, row, side);
            self.mouse_selecting = true;
            self.update_link_hover(Some(event.position), cx);
            cx.notify();
        } else if self.model.borrow_mut().clear_mouse_selection() {
            cx.notify();
        }
    }

    fn terminal_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mouse_selecting &= event.pressed_button == Some(MouseButton::Left);
        if self.mouse_selecting {
            self.extend_pointer_selection(event.position);
            cx.notify();
        }
        self.update_link_hover(Some(event.position), cx);
    }

    fn terminal_mouse_up(
        &mut self,
        event: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::take(&mut self.mouse_selecting) && self.settings.is_none()
        {
            self.extend_pointer_selection(event.position);
            self.update_link_hover(Some(event.position), cx);
            cx.notify();
        }
    }

    fn extend_pointer_selection(&self, position: gpui::Point<Pixels>) {
        if let Some((column, row, side)) = self.pointer_cell(position, true) {
            self.model
                .borrow_mut()
                .extend_mouse_selection(column, row, side);
        }
    }

    fn update_link_hover(
        &mut self,
        position: Option<gpui::Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        self.hover_position = position;
        if self.refresh_link_hover() {
            cx.notify();
        }
    }

    fn refresh_link_hover(&mut self) -> bool {
        let hovered = self
            .hover_position
            .is_some_and(|position| self.terminal_link(position).is_some());
        std::mem::replace(&mut self.link_hover, hovered) != hovered
    }

    fn terminal_link(&self, position: gpui::Point<Pixels>) -> Option<String> {
        if self.mouse_selecting
            || self.settings.is_some()
            || self.model.borrow().copy_mode().is_some()
        {
            return None;
        }
        let (column, row, _) = self.pointer_cell(position, false)?;
        self.model.borrow().link_at(column, row)
    }

    fn pointer_cell(
        &self,
        position: gpui::Point<Pixels>,
        dragging: bool,
    ) -> Option<(usize, usize, alacritty_terminal::index::Side)> {
        let cache = self.paint_cache.borrow();
        let bounds = cache.bounds?;
        let (width, height) = cache.metrics?;
        if !dragging && !bounds.contains(&position) {
            return None;
        }
        let padding = px(TERMINAL_PADDING);
        let offset = position - bounds.origin - point(padding, padding);
        grid_cell(offset, width, height, dragging)
    }

    fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if self.settings_size_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if actions::Action::CopySelection.matches(stroke)
            && self.copy_selection_available()
        {
            if !event.is_held {
                self.copy_selection(cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.model.borrow().copy_mode().is_some() {
            if !event.is_held || stroke.key != "enter" {
                self.copy_key(stroke, cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.handle_settings_key(stroke, cx) {
            cx.stop_propagation();
            return;
        }
        let modifiers = &stroke.modifiers;
        if actions::Action::CopyMode.matches(stroke) {
            if !event.is_held {
                self.start_copy_action(cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let key = Key {
            name: stroke.key.clone(),
            text: stroke.key_char.clone(),
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let action =
            input_action(&key, &self.model.borrow(), self.dimensions.get().1);
        match action {
            InputAction::Paste => self.paste_clipboard(cx),
            InputAction::Scroll(lines) => self.model.borrow_mut().scroll(lines),
            InputAction::Bottom => self.model.borrow_mut().scroll_to_bottom(),
            InputAction::Send(bytes) => {
                self.mouse_selecting = false;
                self.ready_for_input();
                self.send(&bytes);
            }
            InputAction::Ignore => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn start_copy_action(&mut self, cx: &mut Context<Self>) {
        self.mouse_selecting = false;
        self.model.borrow_mut().clear_mouse_selection();
        self.model.borrow_mut().start_copy_mode();
        cx.notify();
    }

    fn copy_selection_available(&self) -> bool {
        self.settings.is_none() || self.model.borrow().copy_mode().is_some()
    }

    fn copy_selection(&self, cx: &mut Context<Self>) {
        let text = self.model.borrow_mut().complete_copy();
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) =
            cx.read_from_clipboard().and_then(|item| item.text())
        {
            self.mouse_selecting = false;
            let bytes = self.model.borrow().paste(&text);
            self.ready_for_input();
            self.send(&bytes);
            cx.notify();
        }
    }

    fn ready_for_input(&self) {
        let mut model = self.model.borrow_mut();
        model.clear_mouse_selection();
        model.scroll_to_bottom();
    }

    fn copy_key(&self, stroke: &gpui::Keystroke, cx: &mut Context<Self>) {
        let modifiers = &stroke.modifiers;
        if modifiers.control
            || modifiers.alt
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        let mut model = self.model.borrow_mut();
        let motion = match stroke.key.as_str() {
            "up" => ViMotion::Up,
            "down" => ViMotion::Down,
            "left" => ViMotion::Left,
            "right" => ViMotion::Right,
            "home" => ViMotion::First,
            "end" => ViMotion::Last,
            "escape" => return model.stop_copy_mode(),
            "enter" if !modifiers.shift => {
                if let Some(url) = model.copy_cursor_link() {
                    cx.open_url(&url);
                }
                return;
            }
            "v" => {
                return model.set_copy_mode(if modifiers.shift {
                    CopyMode::Line
                } else {
                    CopyMode::Character
                });
            }
            _ => return,
        };
        model.move_copy_cursor(motion, modifiers.shift);
    }

    #[allow(clippy::cast_possible_truncation)]
    fn scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.is_some() {
            cx.stop_propagation();
            return;
        }
        let delta: f32 = event.delta.pixel_delta(px(20.)).y.into();
        let lines = (delta / 20.).round().clamp(-100., 100.) as i32;
        let scroll_history = {
            let model = self.model.borrow();
            model.copy_mode().is_some() || !model.alternate_screen()
        };
        if scroll_history {
            self.model.borrow_mut().scroll(lines);
            if self.mouse_selecting {
                self.extend_pointer_selection(event.position);
            }
            self.update_link_hover(Some(event.position), cx);
        } else {
            let key = Key::text(if lines >= 0 { "up" } else { "down" });
            let application_cursor = self.model.borrow().application_cursor();
            if let Some(bytes) = encode_key(&key, application_cursor) {
                self.send(
                    &bytes.repeat(usize::try_from(lines.abs()).unwrap_or(0)),
                );
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn grid_cell(
    offset: gpui::Point<Pixels>,
    width: Pixels,
    height: Pixels,
    dragging: bool,
) -> Option<(usize, usize, alacritty_terminal::index::Side)> {
    use alacritty_terminal::index::Side;

    if width <= px(0.)
        || height <= px(0.)
        || !dragging && (offset.x < px(0.) || offset.y < px(0.))
    {
        return None;
    }
    let column = offset.x.max(px(0.)) / width;
    let row = (offset.y.max(px(0.)) / height).floor() as usize;
    let side = if column.fract() < 0.5 {
        Side::Left
    } else {
        Side::Right
    };
    Some((column.floor() as usize, row, side))
}

#[test]
fn drag_in_left_and_top_padding_snaps_to_first_cell() {
    use alacritty_terminal::index::Side;

    let padding = point(px(-3.), px(-2.));
    assert_eq!(
        grid_cell(padding, px(8.), px(16.), true),
        Some((0, 0, Side::Left))
    );
    assert_eq!(grid_cell(padding, px(8.), px(16.), false), None);
}

impl Render for TerminalView {
    fn render(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Terminal output can change the cell beneath a stationary pointer.
        self.refresh_link_hover();
        let colors = ui_colors(cx);
        let background = self.model.borrow().theme.background;
        let inactive = colors.scheme.inactive_background(background);
        div()
            .id("terminal-surface")
            .relative()
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(inactive))
            .track_focus(&self.focus)
            .focus(|style| style.bg(rgb(background)))
            .when(self.link_hover, Styled::cursor_pointer)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(Self::terminal_mouse_down),
            )
            .on_mouse_move(cx.listener(Self::terminal_mouse_move))
            .on_hover(cx.listener(|view, hovered, _, cx| {
                if !hovered {
                    view.update_link_hover(None, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(Self::terminal_mouse_up),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(Self::terminal_mouse_up),
            )
            .on_scroll(cx.listener(Self::scroll))
            .child(self.terminal_canvas(background, inactive))
            .children(self.status.as_ref().map(|status| {
                div().text_color(rgb(colors.error)).child(status.clone())
            }))
            .children(
                self.model
                    .borrow()
                    .copy_mode()
                    .map(|mode| copy_mode_hint(mode, colors)),
            )
    }
}

impl TerminalView {
    fn terminal_canvas(
        &self,
        background: u32,
        inactive: u32,
    ) -> impl IntoElement {
        let model = self.model.clone();
        let session = self.session.clone();
        let dimensions = self.dimensions.clone();
        let paint_cache = self.paint_cache.clone();
        let focus = self.focus.clone();
        canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                let (width, height) = paint_cache.borrow_mut().metrics(window);
                let physical_cell = grid_dimensions(
                    (width * window.scale_factor()).into(),
                    (height * window.scale_factor()).into(),
                    1.0,
                    1.0,
                );
                model
                    .borrow_mut()
                    .set_cell_pixels(physical_cell.0, physical_cell.1);
                let grid = grid_dimensions(
                    (bounds.size.width - px(TERMINAL_PADDING * 2.)).into(),
                    (bounds.size.height - px(TERMINAL_PADDING * 2.)).into(),
                    width.into(),
                    height.into(),
                );
                if dimensions.get() != grid {
                    match session.resize(grid.0, grid.1) {
                        Ok(()) => {
                            model.borrow_mut().resize(
                                usize::from(grid.0),
                                usize::from(grid.1),
                            );
                            dimensions.set(grid);
                        }
                        Err(error) => eprintln!("{error}"),
                    }
                }
                let mut cache = paint_cache.borrow_mut();
                cache.set_background(if focus.is_focused(window) {
                    background
                } else {
                    inactive
                });
                cache.paint(&model.borrow(), bounds, width, height, window, cx);
            },
        )
        .flex_1()
        .w_full()
        .min_h_0()
    }
}

fn copy_mode_hint(mode: CopyMode, colors: UiColors) -> impl IntoElement {
    let mode = match mode {
        CopyMode::Character => "Copy mode · Characters",
        CopyMode::Line => "Copy mode · Whole lines",
    };
    div()
        .absolute()
        .top_2()
        .right_2()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(colors.raised))
        .text_color(rgb(colors.foreground))
        .child(format!(
            "{mode} · V / Shift+V · Ctrl+Shift+C · Enter opens link · Esc"
        ))
}

fn shortcut_tooltip(
    button: gpui::Stateful<Div>,
    name: &'static str,
    shortcut: &'static str,
) -> gpui::Stateful<Div> {
    button.tooltip(move |_, cx| {
        let label = if shortcut.is_empty() {
            name.to_owned()
        } else {
            format!("{name} · {shortcut}")
        };
        cx.new(|_| Tooltip(label)).into()
    })
}

struct Tooltip(String);

impl Render for Tooltip {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let root = window.root::<TerminalWindow>().flatten();
        let interface =
            root.as_ref().map(|root| root.read(cx).interface_style(cx));
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded_md()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .when_some(interface, |div, interface| {
                div.text_size(interface.pixels())
                    .when_some(interface.family.clone(), |div, family| {
                        div.font_family(family)
                    })
            })
            .child(self.0.clone())
    }
}

fn text_run(
    base_font: &Font,
    text: &str,
    color: u32,
    bold: bool,
    italic: bool,
    underline: bool,
) -> TextRun {
    let mut font = base_font.clone();
    if bold {
        font.weight = FontWeight::BOLD;
    }
    if italic {
        font.style = FontStyle::Italic;
    }
    let color = rgb(color).into();
    TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: underline.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(color),
            wavy: false,
        }),
        strikethrough: None,
    }
}

fn shape_terminal_span(
    span: TextSpan,
    appearance: &Appearance,
    window: &Window,
) -> (usize, ShapedLine) {
    let mut run = text_run(
        &appearance.font,
        &span.text,
        span.foreground,
        span.bold,
        span.italic,
        span.underline,
    );
    let system = window.text_system();
    let size = appearance.pixels();
    let mut line = system.shape_line(
        span.text.into(),
        size,
        std::slice::from_ref(&run),
        None,
    );
    if line.text.as_ref() == "⏵"
        && !line
            .runs
            .iter()
            .any(|shaped| system.advance(shaped.font_id, size, '⏵').is_ok())
    {
        // Keep the terminal cell intact and use a supported display glyph.
        let font = system.resolve_font(&run.font);
        let replacement = if system.advance(font, size, '▶').is_ok() {
            "▶"
        } else {
            ">"
        };
        run.len = replacement.len();
        line = system.shape_line(replacement.into(), size, &[run], None);
    }
    (span.column, line)
}

fn terminal_font(system: &gpui::TextSystem) -> Result<Font, DesktopError> {
    let names = system.all_font_names();
    let preferred = [
        "Consolas",
        "Menlo",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Cascadia Mono",
        "Noto Sans Mono",
    ];
    for family in preferred.iter().copied().chain(
        names
            .iter()
            .filter(|name| name.to_lowercase().contains("mono"))
            .map(String::as_str),
    ) {
        if !names.iter().any(|name| name == family) {
            continue;
        }
        if let Some(candidate) = settings::fixed_width_font(system, family) {
            return Ok(candidate);
        }
    }
    Err(DesktopError::Font)
}

struct CachedRow {
    cells: Vec<CellSnapshot>,
    backgrounds: Vec<crate::presentation::BackgroundSpan>,
    text: Vec<(usize, ShapedLine)>,
}

struct PaintCache {
    observer: Option<benchmark::PaintObserver>,
    appearance: Appearance,
    frame: Frame,
    rows: Vec<CachedRow>,
    background: Option<u32>,
    metrics: Option<(Pixels, Pixels)>,
    bounds: Option<Bounds<Pixels>>,
}

impl PaintCache {
    fn set_background(&mut self, background: u32) {
        if self.background != Some(background) {
            self.background = Some(background);
            self.rows.clear();
        }
    }

    fn set_appearance(&mut self, appearance: Appearance) {
        if self.appearance != appearance {
            self.appearance = appearance;
            self.metrics = None;
            self.rows.clear();
        }
    }

    fn metrics(&mut self, window: &Window) -> (Pixels, Pixels) {
        *self.metrics.get_or_insert_with(|| {
            let system = window.text_system();
            let id = system.resolve_font(&self.appearance.font);
            let font_size = self.appearance.pixels();
            let width = system
                .advance(id, font_size, ' ')
                .expect("verified monospace font")
                .width;
            let height = self.appearance.row_height(system);
            (width, height)
        })
    }

    fn paint(
        &mut self,
        model: &TerminalModel,
        bounds: Bounds<Pixels>,
        width: Pixels,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.bounds = Some(bounds);
        let started = self.observer.as_ref().map(|_| std::time::Instant::now());
        model.update_frame(&mut self.frame);
        let frame = &self.frame;
        for (row, cells) in frame.cells.chunks(frame.columns).enumerate() {
            if self
                .rows
                .get(row)
                .is_some_and(|cached| cached.cells == cells)
            {
                continue;
            }
            let plan = RowPlan::with_theme(
                cells,
                model.theme,
                self.background.unwrap_or(model.theme.background),
            );
            let text = plan
                .text
                .into_iter()
                .map(|span| shape_terminal_span(span, &self.appearance, window))
                .collect();
            let cached = CachedRow {
                cells: cells.to_vec(),
                backgrounds: plan.backgrounds,
                text,
            };
            if row < self.rows.len() {
                self.rows[row] = cached;
            } else {
                self.rows.push(cached);
            }
        }
        self.rows.truncate(frame.rows);
        window.with_content_mask(
            Some(gpui::ContentMask { bounds }),
            |window| {
                for (row, cached) in self.rows.iter().enumerate() {
                    let origin = bounds.origin
                        + point(
                            px(TERMINAL_PADDING),
                            px(TERMINAL_PADDING) + height * row as f32,
                        );
                    for span in &cached.backgrounds {
                        window.paint_quad(fill(
                            Bounds::new(
                                origin
                                    + point(width * span.column as f32, px(0.)),
                                size(width * span.columns as f32, height),
                            ),
                            rgb(span.color),
                        ));
                    }
                    for (column, line) in &cached.text {
                        if let Err(error) = line.paint(
                            origin + point(width * *column as f32, px(0.)),
                            height,
                            gpui::TextAlign::Left,
                            None,
                            window,
                            cx,
                        ) {
                            eprintln!("paint terminal text: {error}");
                        }
                    }
                }
                if let Some((column, row)) = frame.cursor {
                    let origin = bounds.origin
                        + point(
                            px(TERMINAL_PADDING) + width * column as f32,
                            px(TERMINAL_PADDING) + height * row as f32,
                        );
                    window.paint_quad(fill(
                        Bounds::new(origin, size(px(2.), height)),
                        rgb(model.cursor_color()),
                    ));
                }
            },
        );
        if let (Some(observer), Some(started)) = (&self.observer, started) {
            observer.record(started, frame, model.scroll_offset());
        }
    }
}

fn native_edge(edge: WindowEdge) -> ResizeEdge {
    match edge {
        WindowEdge::Top => ResizeEdge::Top,
        WindowEdge::Bottom => ResizeEdge::Bottom,
        WindowEdge::Left => ResizeEdge::Left,
        WindowEdge::Right => ResizeEdge::Right,
        WindowEdge::TopLeft => ResizeEdge::TopLeft,
        WindowEdge::TopRight => ResizeEdge::TopRight,
        WindowEdge::BottomLeft => ResizeEdge::BottomLeft,
        WindowEdge::BottomRight => ResizeEdge::BottomRight,
    }
}

fn titlebar(
    label: &'static str,
    icon: Option<Arc<gpui::RenderImage>>,
    text_size: Pixels,
    colors: UiColors,
    settings_button: impl IntoElement,
    close_button: impl IntoElement,
) -> impl IntoElement {
    div()
        .h(text_size + px(18.))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .bg(rgb(colors.raised))
        .text_color(rgb(colors.foreground))
        .text_size(text_size)
        .on_mouse_down(MouseButton::Left, |event, window, cx| {
            if event.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |event, window, cx| {
            window.show_window_menu(event.position);
            cx.stop_propagation();
        })
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(10.))
                .children(icon.map(|icon| img(icon).size(px(20.)).flex_none()))
                .child(label),
        )
        .child(settings_button)
        .child(chrome_button(colors, "minimize", "−", |window, _| {
            window.minimize_window();
        }))
        .child(chrome_button(colors, "maximize", "□", |window, _| {
            window.zoom_window();
        }))
        .child(close_button)
}

fn chrome_button(
    colors: UiColors,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(42.))
        .h(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|style| style.bg(rgb(colors.hover)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            action(window, cx);
            cx.stop_propagation();
        })
        .child(label)
}
