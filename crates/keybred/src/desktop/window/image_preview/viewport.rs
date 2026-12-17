//! Image sizing and bounded pan coordinates for the viewer.

use gpui::{Bounds, Pixels, Point, Size, point, px, size};

#[derive(Clone, Copy, Default)]
pub(super) struct Viewport {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) image: Size<Pixels>,
}

impl Viewport {
    pub(super) fn image_size(self, zoom: f32) -> Size<Pixels> {
        let fit = if self.image.width > px(0.) && self.image.height > px(0.) {
            (self.bounds.size.width / self.image.width)
                .min(self.bounds.size.height / self.image.height)
                .min(1.)
        } else {
            1.
        };
        size(
            self.image.width * (fit * zoom),
            self.image.height * (fit * zoom),
        )
    }

    pub(super) fn clamp_pan(
        self,
        zoom: f32,
        pan: Point<Pixels>,
    ) -> Point<Pixels> {
        let image = self.image_size(zoom);
        let limits = (image - self.bounds.size) / 2.;
        let clamp = |value: Pixels, limit: Pixels| {
            let limit = limit.max(px(0.));
            value.clamp(-limit, limit)
        };
        point(clamp(pan.x, limits.width), clamp(pan.y, limits.height))
    }

    pub(super) fn zoom_pan(
        self,
        old_zoom: f32,
        zoom: f32,
        pan: Point<Pixels>,
        anchor: Option<Point<Pixels>>,
    ) -> Point<Pixels> {
        let offset = anchor.map_or_else(Point::default, |anchor| {
            anchor - self.bounds.center()
        });
        let pan = self.clamp_pan(old_zoom, pan);
        self.clamp_pan(zoom, offset + (pan - offset) * (zoom / old_zoom))
    }
}

#[test]
fn panning_stays_inside_the_image_and_zoom_keeps_the_pointer_anchor() {
    let viewport = Viewport {
        bounds: Bounds::new(point(px(10.), px(20.)), size(px(100.), px(80.))),
        image: size(px(200.), px(100.)),
    };
    assert_eq!(viewport.image_size(1.), size(px(100.), px(50.)));
    assert_eq!(
        viewport.clamp_pan(2., point(px(200.), px(-200.))),
        point(px(50.), px(-10.)),
    );
    assert_eq!(
        viewport.zoom_pan(
            1.,
            2.,
            Point::default(),
            Some(viewport.bounds.center() + point(px(20.), px(4.))),
        ),
        point(px(-20.), px(-4.)),
    );
    assert_eq!(
        viewport.clamp_pan(1., point(px(50.), px(10.))),
        Point::default(),
    );
}

#[test]
fn fit_centers_small_or_unloaded_images_and_keyboard_zoom_has_no_pointer_anchor()
 {
    let viewport = Viewport {
        bounds: Bounds::new(Point::default(), size(px(100.), px(80.))),
        image: size(px(40.), px(20.)),
    };
    assert_eq!(viewport.image_size(1.), size(px(40.), px(20.)));
    assert_eq!(Viewport::default().image_size(1.), Size::default());
    assert_eq!(
        viewport.zoom_pan(1., 2., Point::default(), None),
        Point::default()
    );
}
