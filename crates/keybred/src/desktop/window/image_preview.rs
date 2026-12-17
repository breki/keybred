//! Image viewer for a Session Stream row.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Bounds, ContentMask, Context, Corners, CursorStyle, Div, FocusHandle,
    Image, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Pixels, Point, Size, StatefulInteractiveElement, Styled,
    Window, canvas, div, point, px, rgb, size,
};

use super::{TerminalWindow, dialogs::Kind, settings, ui_colors};

mod viewport;
use viewport::Viewport;

const ZOOM_STEP: f32 = 1.25;
const MAX_ZOOM: f32 = 8.;

pub(super) struct ImagePreview {
    images: Arc<[Arc<Image>]>,
    index: usize,
    focus: FocusHandle,
    return_focus: FocusHandle,
    viewport: Rc<Cell<Viewport>>,
    zoom: f32,
    pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

impl ImagePreview {
    fn fit(&mut self) {
        self.zoom = 1.;
        self.pan = Point::default();
        self.drag = None;
    }

    fn zoom(&mut self, factor: f32, anchor: Option<Point<Pixels>>) {
        let zoom = (self.zoom * factor).clamp(1., MAX_ZOOM);
        self.pan = self
            .viewport
            .get()
            .zoom_pan(self.zoom, zoom, self.pan, anchor);
        self.zoom = zoom;
    }

    fn pan(&mut self, delta: Point<Pixels>) {
        let viewport = self.viewport.get();
        self.pan = viewport.clamp_pan(
            self.zoom,
            viewport.clamp_pan(self.zoom, self.pan) + delta,
        );
    }

    fn step(&mut self, direction: isize) {
        if let Some(index) = self.index.checked_add_signed(direction)
            && index < self.images.len()
        {
            self.index = index;
            self.viewport.set(Viewport::default());
            self.fit();
        }
    }
}

impl TerminalWindow {
    pub(super) fn open_image_preview(
        &mut self,
        images: Arc<[Arc<Image>]>,
        index: usize,
        return_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= images.len() || self.image_preview.is_some() {
            return;
        }
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.image_preview = Some(ImagePreview {
            images,
            index,
            focus,
            return_focus,
            viewport: Rc::default(),
            zoom: 1.,
            pan: Point::default(),
            drag: None,
        });
        cx.notify();
    }

    fn close_image_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(preview) = self.image_preview.take() {
            preview.return_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn image_preview_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close_image_preview(window, cx);
            return;
        }
        let Some(preview) = &mut self.image_preview else {
            return;
        };
        let step = px(48.);
        match key {
            "+" | "=" => preview.zoom(ZOOM_STEP, None),
            "-" => preview.zoom(1. / ZOOM_STEP, None),
            "0" => preview.fit(),
            "left" => preview.pan(point(step, px(0.))),
            "right" => preview.pan(point(-step, px(0.))),
            "up" => preview.pan(point(px(0.), step)),
            "down" => preview.pan(point(px(0.), -step)),
            "pageup" if !event.is_held => preview.step(-1),
            "pagedown" if !event.is_held => preview.step(1),
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn render_image_preview(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let preview = self.image_preview.as_ref()?;
        Some(
            self.dialog(
                Kind::ImagePreview,
                "Session Stream image",
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .child(Self::image_preview_viewport(preview, cx))
                    .child(Self::image_preview_controls(preview, cx)),
                cx,
            )
            .track_focus(&preview.focus),
        )
    }

    fn image_preview_picture(preview: &ImagePreview) -> impl IntoElement {
        let image = preview.images[preview.index].clone();
        let viewport = preview.viewport.clone();
        let (zoom, pan) = (preview.zoom, preview.pan);
        canvas(
            move |bounds, window, cx| {
                let image = image.use_render_image(window, cx);
                #[expect(clippy::cast_precision_loss, reason = "Decoded images are below the exact f32 integer range")]
                let dimensions = image.as_ref().map_or_else(Size::default, |image| {
                    let raster = image.size(0);
                    size(px(raster.width.0 as f32), px(raster.height.0 as f32))
                });
                let geometry = Viewport {
                    bounds,
                    image: dimensions,
                };
                viewport.set(geometry);
                image.map(|image| (image, geometry))
            },
            move |bounds, image, window, _| {
                if let Some((image, geometry)) = image {
                    let size = geometry.image_size(zoom);
                    let center =
                        bounds.center() + geometry.clamp_pan(zoom, pan);
                    let origin =
                        center - point(size.width / 2., size.height / 2.);
                    window.with_content_mask(
                        Some(ContentMask { bounds }),
                        |window| {
                            if let Err(error) = window.paint_image(
                                bounds,
                                Bounds::new(origin, size),
                                Corners::default(),
                                image,
                                0,
                                false,
                            ) {
                                eprintln!("paint session image: {error}");
                            }
                        },
                    );
                }
            },
        )
        .size_full()
    }

    fn image_preview_viewport(
        preview: &ImagePreview,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("image-preview-viewport")
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(ui_colors(cx).background))
            .cursor(if preview.drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_scroll(cx.listener(|view, event: &gpui::ScrollEvent, _, cx| {
                if let Some(preview) = &mut view.image_preview {
                    let delta: f32 = event.delta.pixel_delta(px(24.)).y.into();
                    preview.zoom(
                        (delta / 120.).clamp(-1., 1.).exp(),
                        Some(event.position),
                    );
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                    if let Some(preview) = &mut view.image_preview {
                        preview.drag = Some(event.position);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(
                |view, event: &gpui::MouseMoveEvent, _, cx| {
                    if let Some(preview) = &mut view.image_preview
                        && let Some(previous) = preview.drag
                    {
                        preview.drag =
                            event.dragging().then_some(event.position);
                        if event.dragging() {
                            preview.pan(event.position - previous);
                        }
                        cx.notify();
                    }
                },
            ))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(Self::finish_image_drag),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(Self::finish_image_drag),
            )
            .child(Self::image_preview_picture(preview))
    }

    fn image_preview_controls(
        preview: &ImagePreview,
        cx: &Context<Self>,
    ) -> Div {
        let control = |id, label, key, change: fn(&mut ImagePreview)| {
            settings::key_button(cx, id, label, key).on_click(cx.listener(
                move |view, _, _, cx| {
                    if let Some(preview) = &mut view.image_preview {
                        change(preview);
                        cx.notify();
                    }
                },
            ))
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .children((preview.images.len() > 1).then(|| {
                div()
                    .flex()
                    .gap_1()
                    .child(control(
                        "image-prev",
                        "‹ Previous",
                        "Page Up",
                        |preview| {
                            preview.step(-1);
                        },
                    ))
                    .child(control(
                        "image-next",
                        "Next ›",
                        "Page Down",
                        |preview| {
                            preview.step(1);
                        },
                    ))
            }))
            .child(control("image-zoom-out", "−", "Minus", |preview| {
                preview.zoom(1. / ZOOM_STEP, None);
            }))
            .child(control("image-zoom-in", "+", "Plus", |preview| {
                preview.zoom(ZOOM_STEP, None);
            }))
            .child(control("image-fit", "⛶ Fit", "0", ImagePreview::fit))
            .child(format!("{:.2}× fit", preview.zoom))
            .child(div().flex_1())
            .child(
                settings::key_button(cx, "image-close", "× Close", "Esc")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.close_image_preview(window, cx);
                    })),
            )
    }

    fn finish_image_drag(
        &mut self,
        _: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(preview) = &mut self.image_preview
            && preview.drag.take().is_some()
        {
            cx.notify();
        }
    }
}
