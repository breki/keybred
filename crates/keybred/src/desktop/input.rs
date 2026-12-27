use super::{
    ClipboardItem, Context, CopyMode, InputAction, Key, KeyDownEvent,
    MouseButton, Pixels, ScrollEvent, TERMINAL_PADDING, TerminalView, ViMotion,
    Window, actions, encode_key, input_action, point, px,
};

impl TerminalView {
    pub(super) fn send(&mut self, bytes: &[u8]) {
        self.status = self
            .session
            .write(bytes)
            .err()
            .map(|error| error.to_string());
    }

    pub(super) fn terminal_mouse_down(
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

    pub(super) fn terminal_mouse_move(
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

    pub(super) fn terminal_mouse_up(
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

    pub(super) fn update_link_hover(
        &mut self,
        position: Option<gpui::Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        self.hover_position = position;
        if self.refresh_link_hover() {
            cx.notify();
        }
    }

    pub(super) fn refresh_link_hover(&mut self) -> bool {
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

    pub(super) fn key(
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
        if actions::Action::LargerText.matches(stroke) {
            if !event.is_held {
                self.toggle_larger_text(cx);
            }
            cx.stop_propagation();
            return;
        }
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

    pub(super) fn toggle_larger_text(&mut self, cx: &mut Context<Self>) {
        self.paint_cache.borrow_mut().toggle_larger_text();
        cx.notify();
    }

    pub(super) fn start_copy_action(&mut self, cx: &mut Context<Self>) {
        self.mouse_selecting = false;
        self.model.borrow_mut().clear_mouse_selection();
        self.model.borrow_mut().start_copy_mode();
        cx.notify();
    }

    pub(super) fn copy_selection_available(&self) -> bool {
        self.settings.is_none() || self.model.borrow().copy_mode().is_some()
    }

    pub(super) fn copy_selection(&self, cx: &mut Context<Self>) {
        let text = self.model.borrow_mut().complete_copy();
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    pub(super) fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn ready_for_input(&self) {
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
    pub(super) fn scroll(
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
