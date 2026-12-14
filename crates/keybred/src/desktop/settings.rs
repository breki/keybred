//! Keyboard-accessible terminal appearance settings.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    Context, Div, Font, FontFeatures, InteractiveElement, IntoElement,
    Keystroke, ParentElement, ScrollHandle, StatefulInteractiveElement, Styled,
    TextSystem, div, font, px, rgb, rgba,
};

use crate::preferences::{
    DEFAULT_SIZE, LineHeight, SizeEntry, TerminalPreferences,
    adjust_line_height, adjust_size,
};

use super::{Appearance, TerminalEvent, TerminalView};

pub(super) fn preferences_path() -> Option<PathBuf> {
    let variable = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(target_os = "windows") {
        variable("APPDATA")
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|path| path.join("Library/Application Support"))
    } else {
        variable("XDG_CONFIG_HOME")
            .or_else(|| variable("HOME").map(|path| path.join(".config")))
    };
    base.map(|path| path.join("keybred").join("terminal.conf"))
}

pub(super) fn fixed_width_font(
    system: &TextSystem,
    family: &str,
) -> Option<Font> {
    let mut candidate = font(family.to_owned());
    candidate.features =
        FontFeatures(Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)]));
    let id = system.resolve_font(&candidate);
    if system.get_font_for_id(id)?.family != candidate.family {
        return None;
    }
    let advance = |ch| {
        system
            .advance(id, px(f32::from(DEFAULT_SIZE)), ch)
            .ok()
            .map(|size| size.width)
    };
    let width = advance(' ')?;
    (width > px(0.)
        && "iW0".chars().all(|ch| {
            advance(ch).is_some_and(|other| (other - width).abs() < px(0.01))
        }))
    .then_some(candidate)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Family,
    Size,
    Spacing,
}

impl Field {
    fn tab(self, backwards: bool) -> Self {
        match (self, backwards) {
            (Self::Spacing, false) | (Self::Size, true) => Self::Family,
            (Self::Family, false) | (Self::Spacing, true) => Self::Size,
            (Self::Size, false) | (Self::Family, true) => Self::Spacing,
        }
    }
}
const SIZE_PRESETS: [u16; 16] =
    [8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 28, 32, 36];

pub(super) struct Panel {
    original: Appearance,
    families: Vec<Font>,
    index: usize,
    field: Field,
    size_entry: SizeEntry,
    size_menu: Option<usize>,
    size_scroll: ScrollHandle,
    error: Option<String>,
}

impl TerminalView {
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        let original = self.paint_cache.borrow().appearance.clone();
        let system = cx.text_system();
        let mut families = system
            .all_font_names()
            .into_iter()
            .filter(|name| {
                !name.starts_with('.') && !name.contains(['\n', '\r'])
            })
            .filter_map(|name| fixed_width_font(system, &name))
            .collect::<Vec<_>>();
        let index = families
            .iter()
            .position(|font| font.family == original.font.family)
            .unwrap_or_else(|| {
                families.insert(0, original.font.clone());
                0
            });
        self.settings = Some(Panel {
            size_entry: SizeEntry::new(original.size),
            original,
            families,
            index,
            field: Field::Family,
            size_menu: None,
            size_scroll: ScrollHandle::new(),
            error: None,
        });
        cx.notify();
    }

    fn adjust_setting(
        &mut self,
        field: Field,
        delta: i16,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        panel.field = field;
        panel.size_menu = None;
        panel.error = None;
        let mut cache = self.paint_cache.borrow_mut();
        let mut appearance = cache.appearance.clone();
        match field {
            Field::Family => {
                panel.index = if delta < 0 {
                    panel
                        .index
                        .checked_sub(1)
                        .unwrap_or(panel.families.len() - 1)
                } else {
                    (panel.index + 1) % panel.families.len()
                };
                appearance.font = panel.families[panel.index].clone();
            }
            Field::Size => {
                appearance.size = adjust_size(appearance.size, delta);
                panel.size_entry = SizeEntry::new(appearance.size);
                panel.size_entry.select_all();
            }
            Field::Spacing => {
                appearance.line_height =
                    adjust_line_height(appearance.line_height, delta);
            }
        }
        cache.set_appearance(appearance);
        cx.notify();
    }

    pub(super) fn cancel_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.settings.take() {
            self.paint_cache.borrow_mut().set_appearance(panel.original);
            cx.notify();
        }
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        if panel.size_entry.value().is_none() {
            panel.field = Field::Size;
            cx.notify();
            return;
        }
        if let Some(path) = &self.preferences_path {
            let cache = self.paint_cache.borrow();
            let preferences = TerminalPreferences {
                family: Some(cache.appearance.font.family.to_string()),
                size: cache.appearance.size,
                line_height: LineHeight::Percent(cache.appearance.line_height),
            };
            if let Err(error) = preferences.save(path) {
                panel.error =
                    Some(format!("Could not save terminal settings: {error}"));
                cx.notify();
                return;
            }
        }
        self.settings = None;
        cx.emit(TerminalEvent::AppearanceSaved(
            self.paint_cache.borrow().appearance.clone(),
        ));
        cx.notify();
    }

    fn preview_typed_size(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        panel.error = None;
        if let Some(size) = panel.size_entry.value() {
            let mut cache = self.paint_cache.borrow_mut();
            let mut appearance = cache.appearance.clone();
            appearance.size = size;
            cache.set_appearance(appearance);
        }
        cx.notify();
    }

    fn toggle_size_menu(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        panel.field = Field::Size;
        if panel.size_menu.take().is_none() {
            let size = self.paint_cache.borrow().appearance.size;
            let index = SIZE_PRESETS
                .iter()
                .enumerate()
                .min_by_key(|(_, preset)| preset.abs_diff(size))
                .map_or(0, |(index, _)| index);
            panel.size_menu = Some(index);
            panel.size_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    fn choose_size(&mut self, size: u16, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.settings {
            panel.field = Field::Size;
            panel.size_menu = None;
            panel.size_entry = SizeEntry::new(size);
            panel.size_entry.select_all();
            self.preview_typed_size(cx);
        }
    }

    pub(super) fn handle_settings_key(
        &mut self,
        stroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = &stroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            modifiers.platform && !modifiers.control
        } else {
            modifiers.control && !modifiers.platform
        };
        if modifiers.control
            && modifiers.alt
            && !modifiers.shift
            && !modifiers.platform
            && stroke.key == "s"
        {
            if self.settings.is_some() {
                self.cancel_settings(cx);
            } else {
                self.open_settings(cx);
            }
            return true;
        }
        let Some(panel) = &mut self.settings else {
            return false;
        };
        let key = stroke.key.as_str();
        if panel.field == Field::Size
            && primary
            && !modifiers.alt
            && !modifiers.shift
        {
            self.size_shortcut(key, cx);
            return true;
        }
        if modifiers.control || modifiers.platform || modifiers.alt {
            return true;
        }
        let field = panel.field;
        if panel.size_menu.is_some() && self.handle_size_menu_key(key, cx) {
            return true;
        }
        let panel = self.settings.as_mut().expect("settings remain open");
        match key {
            "escape" => self.cancel_settings(cx),
            "enter" => self.save_settings(cx),
            "tab" => {
                panel.size_menu = None;
                panel.field = field.tab(modifiers.shift);
                if panel.field == Field::Size {
                    panel.size_entry.select_all();
                }
                cx.notify();
            }
            "space" if field == Field::Size => self.toggle_size_menu(cx),
            "backspace" if field == Field::Size => {
                panel.size_menu = None;
                panel.size_entry.backspace();
                self.preview_typed_size(cx);
            }
            "up" => self.adjust_setting(
                field,
                if field == Field::Family { -1 } else { 1 },
                cx,
            ),
            "down" => self.adjust_setting(
                field,
                if field == Field::Family { 1 } else { -1 },
                cx,
            ),
            "left" if field != Field::Size => {
                self.adjust_setting(field, -1, cx);
            }
            "right" if field != Field::Size => {
                self.adjust_setting(field, 1, cx);
            }
            _ if field == Field::Size => {
                let text = stroke.key_char.as_deref().unwrap_or(key);
                if !text.is_empty()
                    && text.bytes().all(|byte| byte.is_ascii_digit())
                {
                    panel.size_menu = None;
                    panel.size_entry.insert(text);
                    self.preview_typed_size(cx);
                }
            }
            _ => {}
        }
        true
    }

    fn size_shortcut(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        match key {
            "a" => {
                panel.size_menu = None;
                panel.size_entry.select_all();
                cx.notify();
            }
            "v" => {
                if let Some(text) =
                    cx.read_from_clipboard().and_then(|item| item.text())
                {
                    panel.size_menu = None;
                    panel.size_entry.insert(text.trim());
                    self.preview_typed_size(cx);
                }
            }
            _ => {}
        }
    }

    fn handle_size_menu_key(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = &mut self.settings else {
            return false;
        };
        let Some(index) = panel.size_menu else {
            return false;
        };
        let next = match key {
            "escape" | "space" => {
                self.toggle_size_menu(cx);
                return true;
            }
            "enter" => {
                self.choose_size(SIZE_PRESETS[index], cx);
                return true;
            }
            "up" => index.saturating_sub(1),
            "down" => (index + 1).min(SIZE_PRESETS.len() - 1),
            "home" => 0,
            "end" => SIZE_PRESETS.len() - 1,
            _ => return false,
        };
        panel.size_menu = Some(next);
        panel.size_scroll.scroll_to_item(next);
        cx.notify();
        true
    }

    pub(super) fn render_settings(&self, cx: &Context<Self>) -> Option<Div> {
        let panel = self.settings.as_ref()?;
        let appearance = self.paint_cache.borrow().appearance.clone();
        let family = appearance.font.family.clone();
        let row_height = appearance.row_height(cx.text_system());
        let row_pixels = f32::from(row_height);
        let editor = div()
            .id("terminal-settings")
            .w_full()
            .max_w(px(460.))
            .max_h_full()
            .overflow_y_scroll()
            .bg(rgb(0x24_25_37))
            .rounded_lg()
            .border_1()
            .border_color(rgb(0x45_47_5a))
            .p(px(18.))
            .gap(px(12.))
            .flex()
            .flex_col()
            .text_color(rgb(0xcd_d6_f4))
            .text_size(px(14.))
            .child(div().text_size(px(19.)).child("Terminal settings"))
            .child(Self::adjustment_row(
                Field::Family,
                panel.field,
                "Font",
                family.to_string(),
                cx,
            ))
            .child(Self::size_control(panel, cx))
            .child(Self::adjustment_row(
                Field::Spacing,
                panel.field,
                "Line height",
                format!(
                    "{:.2}× · {row_pixels:.0} px",
                    f32::from(appearance.line_height) / 100.0,
                ),
                cx,
            ))
            .child(
                div()
                    .bg(rgb(0x1e_1e_2e))
                    .rounded_md()
                    .p(px(8.))
                    .font_family(family)
                    .text_size(px(f32::from(appearance.size)))
                    .line_height(row_height)
                    .overflow_hidden()
                    .child("Å A\u{0302} 0123 │ ~/project $\njp gy    │ ~/project $"),
            )
            .children(panel.error.as_ref().map(|error| {
                div().text_color(rgb(0xf3_8b_a8)).child(error.clone())
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(0xa6_ad_c8))
                            .child("Tab to switch · Space opens size list"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                button("cancel-settings", "Cancel (Esc)")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.cancel_settings(cx);
                                    })),
                            )
                            .child(
                                button("save-settings", "Save (Enter)")
                                    .bg(rgb(0x89_b4_fa))
                                    .text_color(rgb(0x18_18_25))
                                    .hover(|style| style.bg(rgb(0xb4_be_fe)))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.save_settings(cx);
                                    })),
                            ),
                    ),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x11_11_1b_a0))
                .p(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .child(editor),
        )
    }

    fn adjustment_row(
        field: Field,
        selected: Field,
        label: &'static str,
        value: String,
        cx: &Context<Self>,
    ) -> Div {
        let (previous, next, minus, plus) = if field == Field::Family {
            ("previous-font", "next-font", "‹", "›")
        } else {
            ("decrease-spacing", "increase-spacing", "−", "+")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(0xa6_ad_c8)).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_row()
                    .gap(px(6.))
                    .border_1()
                    .rounded_md()
                    .p(px(2.))
                    .border_color(rgb(if selected == field {
                        0x89_b4_fa
                    } else {
                        0x45_47_5a
                    }))
                    .child(button(previous, minus).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.adjust_setting(field, -1, cx);
                        },
                    )))
                    .child(
                        div().flex_1().min_w_0().text_ellipsis().child(value),
                    )
                    .child(button(next, plus).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.adjust_setting(field, 1, cx);
                        },
                    ))),
            )
    }

    fn size_control(panel: &Panel, cx: &Context<Self>) -> Div {
        let selected = panel.field == Field::Size;
        let value = panel.size_entry.text.clone();
        let editor = button(
            "size-entry",
            div().child(value).bg(rgb(
                if selected
                    && panel.size_entry.all_selected
                    && panel.size_menu.is_none()
                {
                    0x45_56_78
                } else {
                    0x24_25_37
                },
            )),
        )
        .flex_1()
        .cursor_text()
        .on_click(cx.listener(|view, _, _, cx| {
            if let Some(panel) = &mut view.settings {
                panel.field = Field::Size;
                panel.size_menu = None;
                panel.size_entry.select_all();
                cx.notify();
            }
        }));
        let trigger = button(
            "size-dropdown",
            if panel.size_menu.is_some() {
                "▴"
            } else {
                "▾"
            },
        )
        .on_click(cx.listener(|view, _, _, cx| view.toggle_size_menu(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(0xa6_ad_c8)).child("Text size"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .border_1()
                    .rounded_md()
                    .p(px(2.))
                    .border_color(rgb(if selected {
                        0x89_b4_fa
                    } else {
                        0x45_47_5a
                    }))
                    .child(editor)
                    .child(div().text_color(rgb(0xa6_ad_c8)).child("px"))
                    .child(trigger),
            )
            .children(
                panel.size_menu.map(|index| {
                    Self::size_options(index, &panel.size_scroll, cx)
                }),
            )
            .children(panel.size_entry.value().is_none().then(|| {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0xf3_8b_a8))
                    .child("Enter a whole number from 8 to 36.")
            }))
    }

    fn size_options(
        index: usize,
        scroll: &ScrollHandle,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("size-options")
            .h(px(126.))
            .flex_shrink_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .bg(rgb(0x1e_1e_2e))
            .rounded_md()
            .border_1()
            .border_color(rgb(0x45_47_5a))
            .children(SIZE_PRESETS.iter().copied().enumerate().map(
                |(i, size)| {
                    button(("preset", i), format!("{size} px"))
                        .w_full()
                        .h(px(26.))
                        .bg(rgb(if i == index {
                            0x45_56_78
                        } else {
                            0x1e_1e_2e
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.choose_size(size, cx);
                        }))
                },
            ))
    }
}

pub(super) fn button(
    id: impl Into<gpui::ElementId>,
    label: impl IntoElement,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .rounded_md()
        .px(px(8.))
        .py(px(4.))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0x45_47_5a)))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(label)
}
