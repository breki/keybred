//! Keyboard-accessible terminal and interface settings.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, Font, FontFeatures, InteractiveElement, IntoElement,
    Keystroke, ParentElement, Pixels, ScrollHandle, Size,
    StatefulInteractiveElement, Styled, TextSystem, Window, div, font, px,
    relative, rgb, size,
};

use crate::preferences::{
    DEFAULT_SIZE, InterfacePreferences, LineHeight, SizeEntry,
    TerminalPreferences, ThemePreference, adjust_line_height, adjust_size,
};
use crate::projects::{
    ProjectAppearance, ProjectColor, Projects, project_name, project_store,
};
use crate::terminal::TerminalTheme;

use super::actions::Action;
use super::{Appearance, TerminalEvent, TerminalView, ui_colors};

pub(super) fn preferences_path(profile: &str) -> Option<PathBuf> {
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
    base.map(|path| path.join(profile).join("terminal.conf"))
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
    Theme,
    Color,
    FontSource,
    Family,
    Size,
    Spacing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Appearance,
    Interface,
}

impl Group {
    fn shortcut(stroke: &Keystroke) -> Option<Self> {
        let modifiers = &stroke.modifiers;
        if !modifiers.alt || modifiers.control || modifiers.platform {
            return None;
        }
        match stroke.key.as_str() {
            "1" => Some(Self::Appearance),
            "2" => Some(Self::Interface),
            _ => None,
        }
    }
}

const SIZE_PRESETS: [u16; 16] =
    [8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 28, 32, 36];

pub(super) struct Panel {
    dialog_size: super::dialog::DialogSize,
    resize_focused: bool,
    original: Appearance,
    families: Vec<Font>,
    index: usize,
    field: Field,
    size_entry: SizeEntry,
    group: Group,
    interface: InterfacePreferences,
    interface_families: Vec<String>,
    interface_size: SizeEntry,
    menu: Option<usize>,
    menu_scroll: ScrollHandle,
    error: Option<String>,
    project_color: Option<ProjectColor>,
    override_font: bool,
}

fn settings_size() -> Size<Pixels> {
    size(px(660.), px(510.))
}

impl Panel {
    pub(super) fn project_color(&self) -> Option<ProjectColor> {
        self.project_color
    }

    fn edits_font(&self) -> bool {
        self.project_color.is_none() || self.override_font
    }

    fn tab(&mut self, backwards: bool) {
        use Field::{Color, Family, FontSource, Size, Spacing};
        let fields: &[Field] = if self.group == Group::Interface {
            &[Field::Theme, Family, Size]
        } else {
            match (self.project_color, self.override_font) {
                (None, _) => &[Family, Size, Spacing],
                (Some(_), true) => &[Color, FontSource, Family, Size, Spacing],
                (Some(_), false) => &[Color, FontSource],
            }
        };
        let index = fields
            .iter()
            .position(|field| *field == self.field)
            .unwrap_or_default();
        let len = fields.len();
        if !self.resize_focused
            && (backwards && index == 0 || !backwards && index == len - 1)
        {
            self.resize_focused = true;
            self.menu = None;
            return;
        }
        let next = if std::mem::take(&mut self.resize_focused) {
            if backwards { len - 1 } else { 0 }
        } else {
            (index + if backwards { len - 1 } else { 1 }) % len
        };
        self.field = fields[next];
        self.menu = None;
        if self.field == Size {
            self.size_entry_mut().select_all();
        }
    }

    fn size_entry(&self) -> &SizeEntry {
        if self.group == Group::Interface {
            &self.interface_size
        } else {
            &self.size_entry
        }
    }

    fn size_entry_mut(&mut self) -> &mut SizeEntry {
        if self.group == Group::Interface {
            &mut self.interface_size
        } else {
            &mut self.size_entry
        }
    }

    fn select_font(&mut self, appearance: &Appearance) {
        self.index = self
            .families
            .iter()
            .position(|font| font.family == appearance.font.family)
            .unwrap_or_else(|| {
                self.families.insert(0, appearance.font.clone());
                0
            });
        self.size_entry = SizeEntry::new(appearance.size);
    }

    fn option_count(&self, field: Field) -> usize {
        match field {
            Field::Theme => ThemePreference::ALL.len(),
            Field::Color => ProjectColor::ALL.len(),
            Field::FontSource => 2,
            Field::Family if self.group == Group::Interface => {
                self.interface_families.len() + 1
            }
            Field::Family => self.families.len(),
            Field::Size => SIZE_PRESETS.len(),
            Field::Spacing => 0,
        }
    }

    fn selected_option(&self, field: Field, size: u16) -> usize {
        match field {
            Field::Theme => ThemePreference::ALL
                .iter()
                .position(|theme| *theme == self.interface.theme)
                .unwrap_or_default(),
            Field::Color => ProjectColor::ALL
                .iter()
                .position(|color| Some(*color) == self.project_color)
                .unwrap_or_default(),
            Field::FontSource => usize::from(self.override_font),
            Field::Family if self.group == Group::Interface => self
                .interface_families
                .iter()
                .position(|family| {
                    Some(family) == self.interface.family.as_ref()
                })
                .map_or(0, |index| index + 1),
            Field::Family => self.index,
            Field::Size => SIZE_PRESETS
                .iter()
                .enumerate()
                .min_by_key(|(_, preset)| preset.abs_diff(size))
                .map_or(0, |(index, _)| index),
            Field::Spacing => 0,
        }
    }
}

impl TerminalView {
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_appearance_settings(false, cx);
    }

    fn open_appearance_settings(
        &mut self,
        edit_project: bool,
        cx: &mut Context<Self>,
    ) {
        let project = if edit_project {
            let Some(project) = &self.project else {
                return;
            };
            Some(project.appearance.clone())
        } else {
            None
        };
        if self
            .settings
            .as_ref()
            .is_some_and(|panel| panel.project_color.is_some() == edit_project)
        {
            return;
        }
        self.cancel_settings(cx);
        let original = self.paint_cache.borrow().appearance.clone();
        let draft = if edit_project {
            original.clone()
        } else {
            self.global_appearance.clone()
        };
        let system = cx.text_system();
        let names = system
            .all_font_names()
            .into_iter()
            .filter(|name| {
                !name.starts_with('.') && !name.contains(['\n', '\r'])
            })
            .collect::<Vec<_>>();
        let families = names
            .iter()
            .filter_map(|name| fixed_width_font(system, name))
            .collect();
        let interface_families = names
            .into_iter()
            .filter(|name| {
                let candidate = font(name.clone());
                system
                    .get_font_for_id(system.resolve_font(&candidate))
                    .is_some_and(|resolved| resolved.family == candidate.family)
            })
            .collect();
        let mut panel = Panel {
            dialog_size: super::dialog::DialogSize::default(),
            resize_focused: false,
            size_entry: SizeEntry::new(draft.size),
            group: Group::Appearance,
            interface: self.interface.clone(),
            interface_families,
            interface_size: SizeEntry::new(self.interface.size),
            original,
            families,
            index: 0,
            field: if edit_project {
                Field::Color
            } else {
                Field::Family
            },
            menu: None,
            menu_scroll: ScrollHandle::new(),
            error: None,
            project_color: project.as_ref().map(|settings| settings.color),
            override_font: project
                .is_some_and(|settings| settings.font.is_some()),
        };
        panel.select_font(&draft);
        self.paint_cache.borrow_mut().set_appearance(draft);
        self.settings = Some(panel);
        cx.notify();
    }

    fn adjust_setting(
        &mut self,
        field: Field,
        delta: i16,
        cx: &mut Context<Self>,
    ) {
        self.update_setting(field, delta, None, cx);
    }

    fn choose_option(
        &mut self,
        field: Field,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if field == Field::Size {
            self.choose_size(SIZE_PRESETS[index], cx);
        } else {
            self.update_setting(field, 0, Some(index), cx);
        }
    }

    fn update_setting(
        &mut self,
        field: Field,
        delta: i16,
        choice: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        panel.field = field;
        panel.menu = None;
        panel.error = None;
        if panel.group == Group::Interface {
            Self::update_interface(panel, field, delta, choice);
            cx.emit(TerminalEvent::InterfacePreviewChanged);
            cx.notify();
            return;
        }
        let mut appearance = self.paint_cache.borrow().appearance.clone();
        match field {
            Field::Theme => return,
            Field::Color => {
                panel.project_color = panel.project_color.map(|color| {
                    choice.map_or_else(
                        || color.step(delta > 0),
                        |index| ProjectColor::ALL[index],
                    )
                });
            }
            Field::FontSource => {
                panel.override_font =
                    choice.map_or(!panel.override_font, |index| index == 1);
                if !panel.override_font {
                    appearance = self.global_appearance.clone();
                    panel.select_font(&appearance);
                }
            }
            Field::Family => {
                panel.index = choice.unwrap_or_else(|| {
                    if delta < 0 {
                        panel
                            .index
                            .checked_sub(1)
                            .unwrap_or(panel.families.len() - 1)
                    } else {
                        (panel.index + 1) % panel.families.len()
                    }
                });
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
        self.apply_theme(ui_colors(cx).scheme);
        self.paint_cache.borrow_mut().set_appearance(appearance);
        cx.notify();
    }

    fn update_interface(
        panel: &mut Panel,
        field: Field,
        delta: i16,
        choice: Option<usize>,
    ) {
        match field {
            Field::Theme => {
                let len = panel.option_count(field);
                let current = panel.selected_option(field, 0);
                let index = choice.unwrap_or(
                    (current + if delta < 0 { len - 1 } else { 1 }) % len,
                );
                panel.interface.theme = ThemePreference::ALL[index];
            }
            Field::Family => {
                let len = panel.option_count(field);
                let current = panel.selected_option(field, 0);
                let index = choice.unwrap_or(
                    (current + if delta < 0 { len - 1 } else { 1 }) % len,
                );
                panel.interface.family = index
                    .checked_sub(1)
                    .map(|index| panel.interface_families[index].clone());
            }
            Field::Size => {
                panel.interface.size = adjust_size(panel.interface.size, delta);
                panel.interface_size = SizeEntry::new(panel.interface.size);
                panel.interface_size.select_all();
            }
            _ => {}
        }
    }

    fn select_group(&mut self, group: Group, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.settings
            && panel.project_color.is_none()
        {
            panel.group = group;
            panel.field = if group == Group::Interface {
                Field::Theme
            } else {
                Field::Family
            };
            panel.menu = None;
            cx.notify();
        }
    }

    pub(super) fn interface_style(&self) -> &InterfacePreferences {
        self.settings
            .as_ref()
            .map_or(&self.interface, |panel| &panel.interface)
    }

    pub(super) fn cancel_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.settings.take() {
            self.apply_theme(ui_colors(cx).scheme);
            self.paint_cache.borrow_mut().set_appearance(panel.original);
            cx.emit(TerminalEvent::InterfacePreviewChanged);
            cx.notify();
        }
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        if panel.edits_font() && panel.size_entry.value().is_none() {
            panel.group = Group::Appearance;
            panel.field = Field::Size;
            cx.notify();
            return;
        }
        if panel.project_color.is_none()
            && panel.interface_size.value().is_none()
        {
            panel.group = Group::Interface;
            panel.field = Field::Size;
            cx.notify();
            return;
        }
        let draft = self.paint_cache.borrow().appearance.clone();
        let event = if let (Some(color), Some(project)) =
            (panel.project_color, &self.project)
        {
            let appearance = ProjectAppearance {
                color,
                font: panel.override_font.then(|| {
                    let mut font = draft.project_font();
                    if draft.font.family == panel.original.font.family
                        && let Some(saved) = &project.appearance.font
                    {
                        font.family.clone_from(&saved.family);
                    }
                    font
                }),
            };
            let store = self.preferences_path.as_deref().map(project_store);
            let root = project.root.clone();
            if let Err(error) = Projects::default().save_appearance(
                root.clone(),
                appearance.clone(),
                store.as_deref(),
            ) {
                panel.error =
                    Some(format!("Could not save project appearance: {error}"));
                cx.notify();
                return;
            }
            TerminalEvent::ProjectAppearanceSaved(root, appearance)
        } else {
            let preferences = TerminalPreferences {
                family: Some(draft.font.family.to_string()),
                size: draft.size,
                line_height: LineHeight::Percent(draft.line_height),
                interface: panel.interface.clone(),
            };
            if let Some(path) = &self.preferences_path
                && let Err(error) = preferences.save(path)
            {
                panel.error =
                    Some(format!("Could not save terminal settings: {error}"));
                cx.notify();
                return;
            }
            TerminalEvent::AppearanceSaved(draft, panel.interface.clone())
        };
        self.settings = None;
        cx.emit(event);
        cx.notify();
    }

    fn preview_typed_size(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        panel.error = None;
        if let Some(size) = panel.size_entry().value() {
            if panel.group == Group::Interface {
                panel.interface.size = size;
                cx.emit(TerminalEvent::InterfacePreviewChanged);
            } else {
                let mut cache = self.paint_cache.borrow_mut();
                let mut appearance = cache.appearance.clone();
                appearance.size = size;
                cache.set_appearance(appearance);
            }
        }
        cx.notify();
    }

    fn toggle_menu(&mut self, field: Field, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        let close = panel.field == field && panel.menu.is_some();
        panel.field = field;
        panel.menu = None;
        if !close {
            let size = if panel.group == Group::Interface {
                panel.interface.size
            } else {
                self.paint_cache.borrow().appearance.size
            };
            let index = panel.selected_option(field, size);
            panel.menu = Some(index);
            panel.menu_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    fn choose_size(&mut self, size: u16, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.settings {
            panel.field = Field::Size;
            panel.menu = None;
            *panel.size_entry_mut() = SizeEntry::new(size);
            panel.size_entry_mut().select_all();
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
        if Action::Settings.matches(stroke)
            || Action::ProjectSettings.matches(stroke)
        {
            let edit_project = modifiers.shift && self.project.is_some();
            if modifiers.shift && !edit_project {
                return false;
            }
            self.toggle_appearance_settings(edit_project, cx);
            return true;
        }
        let Some(panel) = &mut self.settings else {
            return false;
        };
        let key = stroke.key.as_str();
        if let Some(group) = Group::shortcut(stroke) {
            self.select_group(group, cx);
            return true;
        }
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
        if panel.menu.is_some() && self.handle_menu_key(key, cx) {
            return true;
        }
        let panel = self.settings.as_mut().expect("settings remain open");
        match key {
            "escape" => self.cancel_settings(cx),
            "enter" => self.save_settings(cx),
            "tab" => {
                panel.tab(modifiers.shift);
                cx.notify();
            }
            "space" if panel.option_count(field) > 0 => {
                self.toggle_menu(field, cx);
            }
            "backspace" if field == Field::Size => {
                panel.menu = None;
                panel.size_entry_mut().backspace();
                self.preview_typed_size(cx);
            }
            "up" => self.adjust_setting(
                field,
                if matches!(field, Field::Family | Field::Color) {
                    -1
                } else {
                    1
                },
                cx,
            ),
            "down" => self.adjust_setting(
                field,
                if matches!(field, Field::Family | Field::Color) {
                    1
                } else {
                    -1
                },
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
                    panel.menu = None;
                    panel.size_entry_mut().insert(text);
                    self.preview_typed_size(cx);
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn toggle_appearance_settings(
        &mut self,
        edit_project: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .settings
            .as_ref()
            .is_some_and(|panel| panel.project_color.is_some() == edit_project)
        {
            self.cancel_settings(cx);
        } else {
            self.open_appearance_settings(edit_project, cx);
        }
    }

    fn size_shortcut(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.settings else {
            return;
        };
        match key {
            "a" => {
                panel.menu = None;
                panel.size_entry_mut().select_all();
                cx.notify();
            }
            "v" => {
                if let Some(text) =
                    cx.read_from_clipboard().and_then(|item| item.text())
                {
                    panel.menu = None;
                    panel.size_entry_mut().insert(text.trim());
                    self.preview_typed_size(cx);
                }
            }
            _ => {}
        }
    }

    fn handle_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(panel) = &mut self.settings else {
            return false;
        };
        let Some(index) = panel.menu else {
            return false;
        };
        let field = panel.field;
        let last = panel.option_count(field) - 1;
        let next = match key {
            "escape" | "space" => {
                self.toggle_menu(field, cx);
                return true;
            }
            "enter" => {
                self.choose_option(field, index, cx);
                return true;
            }
            "up" => index.saturating_sub(1),
            "down" => (index + 1).min(last),
            "home" => 0,
            "end" => last,
            _ => return false,
        };
        panel.menu = Some(next);
        panel.menu_scroll.scroll_to_item(next);
        cx.notify();
        true
    }

    pub(super) fn settings_size_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use super::dialog::{DialogSize, Resize};
        let Some(panel) = &mut self.settings else {
            return false;
        };
        let stroke = &event.keystroke;
        let mods = &stroke.modifiers;
        let plain =
            !mods.alt && !mods.control && !mods.platform && !mods.function;
        let action = DialogSize::key(stroke).or_else(|| {
            (panel.resize_focused && plain)
                .then(|| DialogSize::arrow(&stroke.key))
                .flatten()
        });
        if let Some(action) = action {
            if !event.is_held || !matches!(action, Resize::Toggle) {
                panel.dialog_size.apply(
                    action,
                    settings_size(),
                    window.viewport_size(),
                );
                cx.notify();
            }
            return true;
        }
        if panel.resize_focused && plain && stroke.key != "tab" {
            if stroke.key == "escape" && !event.is_held {
                panel.resize_focused = false;
                cx.notify();
            }
            return true;
        }
        false
    }

    pub(super) fn render_settings(&self, cx: &Context<Self>) -> Option<Div> {
        let panel = self.settings.as_ref()?;
        let project_name = self
            .project
            .as_ref()
            .map(|project| project_name(&project.root).into_owned());
        let title = match (&project_name, panel.project_color) {
            (Some(name), Some(_)) => format!("{name} · Project appearance"),
            _ => "Settings".into(),
        };
        let text_size = panel.interface.pixels();
        let editor = div()
            .flex_1()
            .min_h_0()
            .flex()
            .capture_any_mouse_down(cx.listener(|view, _, _, cx| {
                if let Some(panel) = &mut view.settings
                    && std::mem::take(&mut panel.resize_focused)
                {
                    cx.notify();
                }
            }))
            .child(Self::settings_sidebar(panel, cx))
            .child(self.settings_page(panel, project_name.is_some(), cx));
        Some(
            super::dialog::Frame {
                target: (),
                state: panel.dialog_size,
                default: settings_size(),
                text_size,
                title: title.into(),
                grip_focused: panel.resize_focused,
            }
            .render(editor, cx, |view, (), action, viewport, cx| {
                if let Some(panel) = &mut view.settings {
                    if let Some(action) = action {
                        panel.dialog_size.apply(
                            action,
                            settings_size(),
                            viewport,
                        );
                    } else {
                        panel.resize_focused = true;
                        panel.menu = None;
                    }
                    cx.notify();
                }
            })
            .text_size(text_size)
            .when_some(panel.interface.family.clone(), |div, family| {
                div.font_family(family)
            }),
        )
    }

    fn settings_sidebar(panel: &Panel, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let project = panel.project_color.is_some();
        let text_size = panel.interface.pixels();
        div()
            .w((text_size * 8.5).max(px(144.)))
            .max_w(relative(0.4))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(12.))
            .border_r_1()
            .border_color(rgb(colors.border))
            .children(
                [
                    (Group::Appearance, "Appearance", "Alt+1"),
                    (Group::Interface, "Interface", "Alt+2"),
                ]
                .into_iter()
                .filter(|(group, _, _)| !project || *group == Group::Appearance)
                .map(|(group, label, shortcut)| {
                    let button = button(
                        cx,
                        label,
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_ellipsis().child(label))
                            .children((!project).then(|| {
                                div()
                                    .text_color(rgb(colors.muted))
                                    .child(shortcut)
                            })),
                    );
                    (if project {
                        button
                    } else {
                        super::shortcut_tooltip(button, label, shortcut)
                    })
                    .bg(rgb(if panel.group == group {
                        colors.selected
                    } else {
                        colors.panel
                    }))
                    .on_click(cx.listener(
                        move |view, _, _, cx| view.select_group(group, cx),
                    ))
                }),
            )
    }

    fn settings_page(
        &self,
        panel: &Panel,
        has_project: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let appearance = self.paint_cache.borrow().appearance.clone();
        let page = if panel.group == Group::Appearance {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .when(has_project && panel.project_color.is_none(), |div| {
                    div.child(
                        action_button(
                            cx,
                            "project-appearance",
                            "Project appearance",
                            super::actions::Action::ProjectSettings,
                        )
                        .on_click(cx.listener(
                            |view, _, _, cx| {
                                view.open_appearance_settings(true, cx);
                            },
                        )),
                    )
                })
                .child(Self::appearance_fields(panel, &appearance, cx))
                .child(Self::appearance_preview(
                    &appearance,
                    self.model.borrow().theme,
                    cx,
                ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(Self::dropdown(panel, Field::Theme, "Theme", cx))
                .child(Self::dropdown(panel, Field::Family, "App font", cx))
                .child(Self::size_control(panel, "App font size", cx))
        };
        div()
            .id("terminal-settings")
            .flex_1()
            .min_w_0()
            .max_h_full()
            .overflow_y_scroll()
            .p(px(18.))
            .gap(px(12.))
            .flex()
            .flex_col()
            .child(page)
            .children(panel.error.as_ref().map(|error| {
                div().text_color(rgb(colors.error)).child(error.clone())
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
                            .text_color(rgb(colors.muted))
                            .child("Tab to switch · Space opens dropdowns"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                key_button(
                                    cx,
                                    "cancel-settings",
                                    "Cancel",
                                    "Esc",
                                )
                                .on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.cancel_settings(cx);
                                    }),
                                ),
                            )
                            .child(Self::save_button(cx)),
                    ),
            )
    }

    fn save_button(cx: &Context<Self>) -> impl IntoElement {
        let colors = ui_colors(cx);
        super::shortcut_tooltip(
            button_with_hover("save-settings", "Save", colors.accent_hover),
            "Save",
            "Enter",
        )
        .bg(rgb(colors.accent))
        .text_color(rgb(colors.on_accent))
        .on_click(cx.listener(|view, _, _, cx| view.save_settings(cx)))
    }

    fn appearance_fields(
        panel: &Panel,
        appearance: &Appearance,
        cx: &Context<Self>,
    ) -> Div {
        let row_pixels = f32::from(appearance.row_height(cx.text_system()));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(panel.project_color.is_some(), |div| {
                div.child(Self::dropdown(
                    panel,
                    Field::Color,
                    "Project color",
                    cx,
                ))
                .child(Self::dropdown(
                    panel,
                    Field::FontSource,
                    "Font settings",
                    cx,
                ))
            })
            .when(panel.edits_font(), |div| {
                div.child(Self::dropdown(panel, Field::Family, "Font", cx))
                    .child(Self::size_control(panel, "Text size", cx))
                    .child(Self::spacing_control(
                        panel.field,
                        "Line height",
                        format!(
                            "{:.2}× · {row_pixels:.1} px",
                            f32::from(appearance.line_height) / 100.0
                        ),
                        cx,
                    ))
            })
    }

    fn appearance_preview(
        appearance: &Appearance,
        theme: TerminalTheme,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .bg(rgb(theme.background))
            .text_color(rgb(theme.foreground))
            .rounded_md()
            .p(px(8.))
            .font_family(appearance.font.family.clone())
            .text_size(appearance.pixels())
            .line_height(appearance.row_height(cx.text_system()))
            .overflow_hidden()
            .child("Å A\u{0302} 0123 │ ~/project $\njp gy    │ ~/project $")
            .child(
                div().flex().flex_wrap().gap(px(10.)).children(
                    [
                        ("Info", 0x89_b4_fa),
                        ("OK", 0xa6_e3_a1),
                        ("Warning", 0xf9_e2_af),
                        ("Error", 0xf3_8b_a8),
                        ("Muted", 0x58_5b_70),
                    ]
                    .map(|(label, color)| {
                        div()
                            .text_color(rgb(
                                theme.readable_text(color, theme.background)
                            ))
                            .child(label)
                    }),
                ),
            )
    }

    fn spacing_control(
        selected: Field,
        label: &'static str,
        value: String,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(colors.muted)).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_row()
                    .gap(px(6.))
                    .border_1()
                    .rounded_md()
                    .p(px(2.))
                    .border_color(rgb(if selected == Field::Spacing {
                        colors.accent
                    } else {
                        colors.border
                    }))
                    .child(
                        super::shortcut_tooltip(
                            button(cx, "decrease-spacing", "−"),
                            "Decrease line height",
                            "Down when selected",
                        )
                        .on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.adjust_setting(Field::Spacing, -1, cx);
                            },
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().text_ellipsis().child(value),
                    )
                    .child(
                        super::shortcut_tooltip(
                            button(cx, "increase-spacing", "+"),
                            "Increase line height",
                            "Up when selected",
                        )
                        .on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.adjust_setting(Field::Spacing, 1, cx);
                            },
                        )),
                    ),
            )
    }

    fn dropdown(
        panel: &Panel,
        field: Field,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let open = panel.field == field && panel.menu.is_some();
        let current = panel.selected_option(field, 0);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(colors.muted)).child(label))
            .child(
                super::shortcut_tooltip(
                    button(
                        cx,
                        label,
                        Self::option_label(panel, field, current),
                    ),
                    label,
                    "Space when selected",
                )
                .flex()
                .items_center()
                .justify_between()
                .border_1()
                .border_color(rgb(if panel.field == field {
                    colors.accent
                } else {
                    colors.border
                }))
                .child(if open { "▴" } else { "▾" })
                .on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.toggle_menu(field, cx);
                    },
                )),
            )
            .children(
                panel
                    .menu
                    .filter(|_| open)
                    .map(|index| Self::options(panel, field, index, cx)),
            )
    }

    fn option_label(panel: &Panel, field: Field, index: usize) -> Div {
        let mut label = div().min_w_0().flex().gap(px(8.)).items_center();
        let text = match field {
            Field::Theme => ThemePreference::ALL[index].label().into(),
            Field::Color => {
                let color = ProjectColor::ALL[index];
                label = label.child(
                    div()
                        .flex_none()
                        .size(px(12.))
                        .rounded_sm()
                        .bg(rgb(color.rgb())),
                );
                color.label().into()
            }
            Field::FontSource => {
                ["Inherit global settings", "Override for this project"][index]
                    .into()
            }
            Field::Family if panel.group == Group::Interface => {
                index.checked_sub(1).map_or_else(
                    || "System default".into(),
                    |index| panel.interface_families[index].clone(),
                )
            }
            Field::Family => panel.families[index].family.to_string(),
            Field::Size => format!("{} px", SIZE_PRESETS[index]),
            Field::Spacing => unreachable!("line height has no dropdown"),
        };
        label.child(div().min_w_0().truncate().child(text))
    }

    fn size_control(
        panel: &Panel,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let selected = panel.field == Field::Size;
        let entry = panel.size_entry();
        let value = entry.text.clone();
        let editor = button(
            cx,
            "size-entry",
            div().child(value).bg(rgb(
                if selected && entry.all_selected && panel.menu.is_none() {
                    colors.selected
                } else {
                    colors.panel
                },
            )),
        )
        .flex_1()
        .cursor_text()
        .on_click(cx.listener(|view, _, _, cx| {
            if let Some(panel) = &mut view.settings {
                panel.field = Field::Size;
                panel.menu = None;
                panel.size_entry_mut().select_all();
                cx.notify();
            }
        }));
        let trigger = button(
            cx,
            "size-dropdown",
            if selected && panel.menu.is_some() {
                "▴"
            } else {
                "▾"
            },
        )
        .on_click(
            cx.listener(|view, _, _, cx| view.toggle_menu(Field::Size, cx)),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(colors.muted)).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .border_1()
                    .rounded_md()
                    .p(px(2.))
                    .border_color(rgb(if selected {
                        colors.accent
                    } else {
                        colors.border
                    }))
                    .child(editor)
                    .child(div().text_color(rgb(colors.muted)).child("px"))
                    .child(trigger),
            )
            .children(
                panel
                    .menu
                    .filter(|_| selected)
                    .map(|index| Self::options(panel, Field::Size, index, cx)),
            )
            .children(entry.value().is_none().then(|| {
                div()
                    .text_color(rgb(colors.error))
                    .child("Enter a whole number from 8 to 36.")
            }))
    }

    fn options(
        panel: &Panel,
        field: Field,
        index: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let row_height = panel.interface.pixels() + px(10.);
        div()
            .id("settings-options")
            .h(if field == Field::FontSource {
                row_height * 2. + px(2.)
            } else {
                px(126.)
            })
            .flex_shrink_0()
            .overflow_y_scroll()
            .track_scroll(&panel.menu_scroll)
            .bg(rgb(colors.background))
            .rounded_md()
            .border_1()
            .border_color(rgb(colors.border))
            .children((0..panel.option_count(field)).map(|i| {
                super::shortcut_tooltip(
                    button(
                        cx,
                        ("settings-option", i),
                        Self::option_label(panel, field, i),
                    ),
                    "Choose option",
                    "Enter when selected",
                )
                .w_full()
                .h(row_height)
                .bg(rgb(if i == index {
                    colors.selected
                } else {
                    colors.background
                }))
                .on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.choose_option(field, i, cx);
                    },
                ))
            }))
    }
}

pub(super) fn button(
    cx: &gpui::App,
    id: impl Into<gpui::ElementId>,
    label: impl IntoElement,
) -> gpui::Stateful<Div> {
    button_with_hover(id, label, ui_colors(cx).hover)
}

pub(super) fn action_button(
    cx: &gpui::App,
    id: impl Into<gpui::ElementId>,
    label: impl IntoElement,
    action: super::actions::Action,
) -> gpui::Stateful<Div> {
    let button = match action.icon() {
        Some(path) => button(cx, id, icon_label(cx, label, path)),
        None => button(cx, id, label),
    };
    super::shortcut_tooltip(button, action.title(), action.shortcut())
}

fn icon_label(
    cx: &gpui::App,
    label: impl IntoElement,
    path: &'static str,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            gpui::svg()
                .path(path)
                .size(px(16.))
                .flex_none()
                .text_color(rgb(ui_colors(cx).foreground)),
        )
        .child(div().flex_1().min_w_0().child(label))
}

pub(super) fn key_icon_button(
    cx: &gpui::App,
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    shortcut: &'static str,
    icon: &'static str,
) -> gpui::Stateful<Div> {
    super::shortcut_tooltip(
        button(cx, id, icon_label(cx, label, icon)),
        label,
        shortcut,
    )
}

pub(super) fn key_button(
    cx: &gpui::App,
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    shortcut: &'static str,
) -> gpui::Stateful<Div> {
    super::shortcut_tooltip(button(cx, id, label), label, shortcut)
}

fn button_with_hover(
    id: impl Into<gpui::ElementId>,
    label: impl IntoElement,
    hover_color: u32,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .rounded_md()
        .px(px(8.))
        .py(px(4.))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(hover_color)))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(label)
}
