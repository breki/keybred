//! Shared sizing and controls for in-app dialogs.

mod frame;

pub(super) use frame::{Frame, body_height};

use gpui::{Keystroke, Pixels, Size, px, size};

const MARGIN: f32 = 12.;
const STEP: f32 = 24.;
pub(super) const SIZE_SHORTCUTS: &str = "Alt+Arrow keys · Ctrl+Alt+M";

#[derive(Clone, Copy, Default)]
pub(super) struct DialogSize {
    requested: Option<Size<Pixels>>,
    maximized: bool,
}

impl DialogSize {
    pub(super) fn fit(
        self,
        default: Size<Pixels>,
        viewport: Size<Pixels>,
    ) -> Size<Pixels> {
        let fit = |requested: Pixels, available: Pixels, minimum: f32| {
            let maximum = (available - px(MARGIN * 2.)).max(px(1.));
            if self.maximized {
                maximum
            } else {
                requested.clamp(px(minimum).min(maximum), maximum)
            }
        };
        let requested = self.requested.unwrap_or(default);
        size(
            fit(requested.width, viewport.width, 320.),
            fit(requested.height, viewport.height, 200.),
        )
    }

    pub(super) fn key(stroke: &Keystroke) -> Option<Resize> {
        let mods = &stroke.modifiers;
        if !mods.alt || mods.shift || mods.platform || mods.function {
            return None;
        }
        match (mods.control, stroke.key.as_str()) {
            (true, "m") => Some(Resize::Toggle),
            (false, key) => Self::arrow(key),
            _ => None,
        }
    }

    pub(super) fn arrow(key: &str) -> Option<Resize> {
        let (x, y) = match key {
            "left" => (-STEP, 0.),
            "right" => (STEP, 0.),
            "up" => (0., -STEP),
            "down" => (0., STEP),
            _ => return None,
        };
        Some(Resize::By(size(px(x), px(y))))
    }

    pub(super) fn apply(
        &mut self,
        action: Resize,
        default: Size<Pixels>,
        viewport: Size<Pixels>,
    ) {
        match action {
            Resize::Toggle => self.maximized = !self.maximized,
            Resize::By(delta) => {
                self.maximized = false;
                let current = self.fit(default, viewport);
                self.set(
                    size(
                        current.width + delta.width,
                        current.height + delta.height,
                    ),
                    viewport,
                );
            }
            Resize::To(requested) => self.set(requested, viewport),
        }
    }

    fn set(&mut self, requested: Size<Pixels>, viewport: Size<Pixels>) {
        self.maximized = false;
        self.requested = None;
        self.requested = Some(self.fit(requested, viewport));
    }
}

#[derive(Clone, Copy)]
pub(super) enum Resize {
    Toggle,
    By(Size<Pixels>),
    To(Size<Pixels>),
}

#[test]
fn maximize_and_restore_preserve_the_resized_dimensions() {
    let viewport = size(px(1200.), px(900.));
    let default = size(px(600.), px(480.));
    let mut state = DialogSize::default();
    let grow = DialogSize::arrow("right").unwrap();
    state.apply(grow, default, viewport);
    let resized = size(px(624.), px(480.));
    assert_eq!(state.fit(default, viewport), resized);
    state.apply(Resize::Toggle, default, viewport);
    assert_eq!(state.fit(default, viewport), size(px(1176.), px(876.)));
    state.apply(Resize::Toggle, default, viewport);
    assert_eq!(state.fit(default, viewport), resized);
    assert_eq!(
        state.fit(default, size(px(240.), px(140.))),
        size(px(216.), px(116.))
    );
}

#[test]
fn keyboard_resizing_keeps_plain_navigation_and_clamps_the_size() {
    let default = size(px(600.), px(480.));
    let viewport = size(px(800.), px(600.));
    let key = |binding| DialogSize::key(&Keystroke::parse(binding).unwrap());
    let mut state = DialogSize::default();
    assert!(key("left").is_none());
    assert!(key("ctrl-alt-left").is_none());
    assert!(key("ctrl-alt-shift-m").is_none());
    assert!(key("alt-x").is_none());
    state.apply(key("ctrl-alt-m").unwrap(), default, viewport);
    state.apply(key("alt-up").unwrap(), default, viewport);
    assert_eq!(state.fit(default, viewport), size(px(600.), px(456.)));
    state.apply(Resize::To(size(px(2000.), px(20.))), default, viewport);
    assert_eq!(state.fit(default, viewport), size(px(776.), px(200.)));
}
