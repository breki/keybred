//! Native window placement, including the X11 window-manager requests.

use std::path::PathBuf;

use gpui::{App, Bounds, Window, WindowBounds, px, size};

use super::window_state::WindowState;

pub(super) struct WindowPlacement {
    path: PathBuf,
    state: WindowState,
    x11: bool,
    restore_x11: bool,
    #[cfg(target_os = "linux")]
    x11_window: Option<X11Window>,
}

impl WindowPlacement {
    pub(super) fn open(path: PathBuf, cx: &App) -> Self {
        let positionable = cx.compositor_name() != "Wayland";
        let x11 = cx.compositor_name() == "X11";
        let saved = WindowState::load(&path).unwrap_or_else(|error| {
            eprintln!("read window state: {error}");
            None
        });
        let displays = cx.displays();
        let primary = cx
            .primary_display()
            .or_else(|| displays.first().cloned())
            .map_or_else(
                || Bounds::maximized(None, cx),
                |display| display.bounds(),
            );
        let bounds = saved.map_or_else(
            || WindowBounds::centered(None, size(px(1000.), px(640.)), cx),
            |saved| {
                saved.restore(
                    primary,
                    displays.into_iter().map(|display| display.bounds()),
                    positionable,
                )
            },
        );
        Self {
            path,
            state: WindowState::new(bounds, positionable),
            x11,
            restore_x11: x11 && saved.is_some(),
            #[cfg(target_os = "linux")]
            x11_window: None,
        }
    }

    pub(super) fn bounds(&self) -> WindowBounds {
        if self.restore_x11 {
            // Place the normal rectangle before applying the saved mode.
            WindowBounds::Windowed(self.state.bounds.get_bounds())
        } else {
            self.state.bounds
        }
    }

    pub(super) fn needs_tracking(&self) -> bool {
        self.x11
    }

    #[cfg(target_os = "linux")]
    pub(super) fn restore_after_mapping(&self, window: &Window) {
        if self.restore_x11 {
            let saved = self.state.bounds;
            window.on_next_frame(move |window, _| {
                restore_x11_placement(window, saved);
            });
        }
    }

    pub(super) fn capture(&mut self, window: &Window) {
        let current = if self.x11 && window.is_fullscreen() {
            // GPUI does not include fullscreen in its X11 window bounds.
            WindowBounds::Fullscreen(window.bounds())
        } else {
            window.window_bounds()
        };
        #[cfg(target_os = "linux")]
        let current = if self.x11 {
            if self.x11_window.is_none() {
                self.x11_window = find_x11_window().ok().flatten();
            }
            match self.x11_window.as_ref().map(|x11| x11.bounds(window)) {
                Some(Ok(Some(bounds))) => bounds,
                Some(Ok(None)) => return,
                _ => current,
            }
        } else {
            current
        };
        let Bounds { size, .. } = current.get_bounds();
        if size.width > px(0.) && size.height > px(0.) {
            self.state.capture(current, self.x11);
        }
    }

    pub(super) fn save(&mut self, window: &Window) {
        self.capture(window);
        if let Err(error) = self.state.save(&self.path) {
            eprintln!("save window state: {error}");
        }
    }
}

#[cfg(target_os = "linux")]
fn restore_x11_placement(window: &Window, saved: WindowBounds) {
    if let Err(error) = move_x11_window(window, saved) {
        eprintln!("restore X11 position: {error}");
    }
    match saved {
        WindowBounds::Windowed(_) => {}
        WindowBounds::Maximized(_) => window.zoom_window(),
        WindowBounds::Fullscreen(_) => window.toggle_fullscreen(),
    }
}

#[cfg(target_os = "linux")]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn move_x11_window(window: &Window, saved: WindowBounds) -> anyhow::Result<()> {
    use x11rb::protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, Gravity,
    };

    let Some(X11Window {
        connection,
        root,
        id,
        ..
    }) = find_x11_window()?
    else {
        return Ok(());
    };
    let atom = |name| -> anyhow::Result<_> {
        Ok(connection.intern_atom(false, name)?.reply()?.atom)
    };
    let origin = saved.get_bounds().origin;
    let scale = window.scale_factor();
    let mut x = f32::from(origin.x * scale).round() as i32;
    let mut y = f32::from(origin.y * scale).round() as i32;
    let extents = connection
        .get_property(
            false,
            id,
            atom(b"_NET_FRAME_EXTENTS")?,
            AtomEnum::CARDINAL,
            0,
            4,
        )?
        .reply()?;
    let frame_offset = extents.value32().and_then(|mut values| {
        Some((
            i32::try_from(values.next()?).ok()?,
            i32::try_from(values.nth(1)?).ok()?,
        ))
    });
    let gravity = if let Some((left, top)) = frame_offset {
        // Frame coordinates retain the window manager's usual unmaximize offset.
        x -= left;
        y -= top;
        0
    } else {
        u32::from(Gravity::STATIC)
    };
    let flags = gravity | (1 << 8) | (1 << 9) | (1 << 12);
    let event = ClientMessageEvent::new(
        32,
        id,
        atom(b"_NET_MOVERESIZE_WINDOW")?,
        [flags, x as u32, y as u32, 0, 0],
    );
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )?
        .check()?;
    Ok(())
}

#[cfg(target_os = "linux")]
x11rb::atom_manager! {
    ModeAtoms: ModeAtomsCookie {
        state: b"_NET_WM_STATE".as_slice(),
        fullscreen: b"_NET_WM_STATE_FULLSCREEN".as_slice(),
        maximized_vertically: b"_NET_WM_STATE_MAXIMIZED_VERT".as_slice(),
        maximized_horizontally: b"_NET_WM_STATE_MAXIMIZED_HORZ".as_slice(),
    }
}

#[cfg(target_os = "linux")]
struct X11Window {
    connection: x11rb::rust_connection::RustConnection,
    root: u32,
    id: u32,
    atoms: ModeAtoms,
}

#[cfg(target_os = "linux")]
impl X11Window {
    fn bounds(&self, window: &Window) -> anyhow::Result<Option<WindowBounds>> {
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, MapState};

        let connection = &self.connection;
        let attributes = connection.get_window_attributes(self.id)?;
        let states = connection.get_property(
            false,
            self.id,
            self.atoms.state,
            AtomEnum::ATOM,
            0,
            u32::MAX,
        )?;
        let translated =
            connection.translate_coordinates(self.id, self.root, 0, 0)?;
        let geometry = connection.get_geometry(self.id)?;
        if attributes.reply()?.map_state != MapState::VIEWABLE {
            return Ok(None);
        }
        let states = states.reply()?;
        let contains = |atom| {
            states
                .value32()
                .is_some_and(|mut states| states.any(|value| value == atom))
        };
        let translated = translated.reply()?;
        let geometry = geometry.reply()?;
        let scale = window.scale_factor();
        let pixels = |value: f32| px(value / scale);
        let bounds = Bounds::new(
            gpui::point(
                pixels(f32::from(translated.dst_x)),
                pixels(f32::from(translated.dst_y)),
            ),
            size(
                pixels(f32::from(geometry.width)),
                pixels(f32::from(geometry.height)),
            ),
        );
        // Read the WM state with the geometry rather than trusting callback order.
        let mode = if contains(self.atoms.fullscreen) {
            WindowBounds::Fullscreen(bounds)
        } else if contains(self.atoms.maximized_vertically)
            && contains(self.atoms.maximized_horizontally)
        {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        Ok(Some(mode))
    }
}

#[cfg(target_os = "linux")]
fn find_x11_window() -> anyhow::Result<Option<X11Window>> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

    let (connection, screen) = x11rb::connect(None)?;
    let root = connection.setup().roots[screen].root;
    let client_list = connection
        .intern_atom(true, b"_NET_CLIENT_LIST")?
        .reply()?
        .atom;
    if client_list == 0 {
        return Ok(None);
    }
    let clients = connection
        .get_property(false, root, client_list, AtomEnum::WINDOW, 0, u32::MAX)?
        .reply()?;
    let pid_atom = connection.intern_atom(true, b"_NET_WM_PID")?.reply()?.atom;
    // Keybred owns one top-level window per process.
    let id = clients.value32().into_iter().flatten().find(|&id| {
        connection
            .get_property(false, id, pid_atom, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32()?.next())
            == Some(std::process::id())
    });
    let Some(id) = id else {
        return Ok(None);
    };
    let atoms = ModeAtoms::new(&connection)?.reply()?;
    Ok(Some(X11Window {
        connection,
        root,
        id,
        atoms,
    }))
}
