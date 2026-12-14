//! Geometry and mode saved independently of terminal preferences.

use std::fs;
use std::io;
use std::path::Path;

use gpui::{Bounds, Pixels, Size, WindowBounds, point, px, size};

use crate::preferences::write_config;

pub(super) const MIN_WINDOW_SIZE: Size<Pixels> = size(px(320.), px(200.));

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WindowState {
    pub(super) bounds: WindowBounds,
    position_known: bool,
}

impl WindowState {
    pub(super) fn new(bounds: WindowBounds, position_known: bool) -> Self {
        Self {
            bounds: if position_known {
                bounds
            } else {
                replace_bounds(
                    bounds,
                    bounds.get_bounds().map_origin(|_| px(0.)),
                )
            },
            position_known,
        }
    }

    pub(super) fn capture(&mut self, current: WindowBounds, x11: bool) {
        self.bounds = if x11 && !matches!(current, WindowBounds::Windowed(_)) {
            // GPUI's X11 backend reports the expanded bounds in these modes.
            replace_bounds(current, self.bounds.get_bounds())
        } else {
            Self::new(current, self.position_known).bounds
        };
    }

    pub(super) fn restore(
        self,
        primary: Bounds<Pixels>,
        displays: impl IntoIterator<Item = Bounds<Pixels>>,
        positionable: bool,
    ) -> WindowBounds {
        let saved = self.bounds.get_bounds();
        let display = (self.position_known && positionable)
            .then(|| {
                displays
                    .into_iter()
                    .find(|display| display.contains(&saved.origin))
            })
            .flatten();
        let screen = display.unwrap_or(primary);
        let size = size(
            saved
                .size
                .width
                .max(MIN_WINDOW_SIZE.width)
                .min(screen.size.width),
            saved
                .size
                .height
                .max(MIN_WINDOW_SIZE.height)
                .min(screen.size.height),
        );
        let bounds = if display.is_some() {
            Bounds::new(
                point(
                    saved
                        .origin
                        .x
                        .min(screen.origin.x + screen.size.width - size.width),
                    saved.origin.y.min(
                        screen.origin.y + screen.size.height - size.height,
                    ),
                ),
                size,
            )
        } else {
            Bounds::centered_at(screen.center(), size)
        };
        replace_bounds(self.bounds, bounds)
    }

    pub(super) fn load(path: &Path) -> io::Result<Option<Self>> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(Self::decode(&contents)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn save(self, path: &Path) -> io::Result<()> {
        write_config(path, &self.encode())
    }

    fn decode(contents: &str) -> Option<Self> {
        let mut fields = contents.split_whitespace();
        let mode = fields.next()?;
        let size =
            size(parse_pixels(fields.next()?)?, parse_pixels(fields.next()?)?);
        if size.width <= px(0.) || size.height <= px(0.) {
            return None;
        }
        let origin = match (fields.next(), fields.next(), fields.next()) {
            (None, None, None) => None,
            (Some(x), Some(y), None) => {
                Some(point(parse_pixels(x)?, parse_pixels(y)?))
            }
            _ => return None,
        };
        let bounds = Bounds::new(origin.unwrap_or_default(), size);
        let bounds = match mode {
            "windowed" => WindowBounds::Windowed(bounds),
            "maximized" => WindowBounds::Maximized(bounds),
            "fullscreen" => WindowBounds::Fullscreen(bounds),
            _ => return None,
        };
        Some(Self::new(bounds, origin.is_some()))
    }

    fn encode(self) -> String {
        let mode = match self.bounds {
            WindowBounds::Windowed(_) => "windowed",
            WindowBounds::Maximized(_) => "maximized",
            WindowBounds::Fullscreen(_) => "fullscreen",
        };
        let bounds = self.bounds.get_bounds();
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if self.position_known {
            let x = f32::from(bounds.origin.x);
            let y = f32::from(bounds.origin.y);
            format!("{mode} {width} {height} {x} {y}\n")
        } else {
            format!("{mode} {width} {height}\n")
        }
    }
}

fn replace_bounds(mode: WindowBounds, bounds: Bounds<Pixels>) -> WindowBounds {
    match mode {
        WindowBounds::Windowed(_) => WindowBounds::Windowed(bounds),
        WindowBounds::Maximized(_) => WindowBounds::Maximized(bounds),
        WindowBounds::Fullscreen(_) => WindowBounds::Fullscreen(bounds),
    }
}

fn parse_pixels(value: &str) -> Option<Pixels> {
    let value = value.parse::<f32>().ok()?;
    value.is_finite().then(|| px(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn maximized_and_fullscreen_keep_windowed_bounds_on_x11() {
        let normal = rect(-800., 40., 720., 480.);
        let screen = rect(-1280., 0., 1280., 800.);
        let mut state = WindowState::new(WindowBounds::Windowed(normal), true);
        state.capture(WindowBounds::Maximized(screen), true);
        assert_eq!(state.bounds, WindowBounds::Maximized(normal));
        state.capture(WindowBounds::Fullscreen(screen), true);
        assert_eq!(WindowState::decode(&state.encode()), Some(state));
        assert_eq!(state.bounds, WindowBounds::Fullscreen(normal));
    }

    #[test]
    fn unavailable_position_centers_without_losing_mode_or_size() {
        let screen = rect(0., 0., 1280., 800.);
        let normal = rect(-850., 30., 720., 480.);
        let state = WindowState::new(WindowBounds::Maximized(normal), true);
        assert_eq!(
            state.restore(screen, [screen], true),
            WindowBounds::Maximized(rect(280., 160., 720., 480.)),
        );
        let state = WindowState::new(WindowBounds::Windowed(normal), false);
        assert_eq!(WindowState::decode(&state.encode()), Some(state));
        assert_eq!(
            state.restore(screen, [screen], true),
            WindowBounds::Windowed(rect(280., 160., 720., 480.)),
        );
    }

    #[test]
    fn saved_window_round_trips_and_fits_the_current_displays() {
        let screen = rect(0., 0., 1280., 800.);
        let second = rect(-1920., 0., 1920., 1080.);
        let normal = rect(-900., 100., 700., 500.);
        let state = WindowState::new(WindowBounds::Windowed(normal), true);
        assert_eq!(
            state.restore(screen, [screen, second], true),
            WindowBounds::Windowed(normal),
        );
        let large = WindowState::new(
            WindowBounds::Windowed(rect(1200., 600., 1500., 1200.)),
            true,
        );
        assert_eq!(
            large.restore(screen, [screen], true),
            WindowBounds::Windowed(screen),
        );
        let root = std::env::temp_dir()
            .join(format!("keybred-window-state-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("window.conf");
        assert_eq!(WindowState::load(&path).unwrap(), None);
        state.save(&path).unwrap();
        assert_eq!(WindowState::load(&path).unwrap(), Some(state));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_state_is_ignored() {
        for value in [
            "windowed NaN 200",
            "maximized 200 0",
            "fullscreen 400 300 25",
            "unknown 640 480",
            "windowed 400 300 25 10 extra",
            "windowed 400 300 inf 0",
        ] {
            assert_eq!(WindowState::decode(value), None);
        }
    }
}
