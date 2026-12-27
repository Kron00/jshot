//! Screen placement and the mapping between image pixels and editor points.
use crate::geometry::{Point, Rect, Size, pt, rect};

/// Place the popup below the snip, then above, then inside a full-screen snip.
pub fn popup(near: Rect, screen: Rect, size: Size) -> Rect {
    let safe = screen.inset(10.0);
    let mut r = rect(near.right() - size.w, near.bottom() + 10.0, size.w, size.h);
    if r.bottom() > safe.bottom() {
        r.y = near.y - size.h - 10.0;
        if r.y < safe.y {
            r.y = near.bottom() - size.h - 10.0;
        }
    }
    r.moved_inside(&safe).rounded()
}

/// Leave a gap at the pointer even in the bottom corners.
pub fn dimension_label(p: Point, screen: Rect, size: Size) -> Rect {
    let safe = screen.inset(6.0);
    let mut r = rect(p.x + 15.0, p.y + 15.0, size.w, size.h);
    if r.right() > safe.right() {
        r.x = p.x - 15.0 - size.w;
    }
    if r.bottom() > safe.bottom() {
        r.y = p.y - 15.0 - size.h;
    }
    r.moved_inside(&safe).rounded()
}

/// The origin is where pixel (0,0) lands, even if it is outside the crop.
#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub origin: Point,
    pub scale: f64,
}

impl Viewport {
    pub fn fit(image: Rect, view: Rect, native: f64) -> Self {
        let safe = view.inset(16.0);
        let scale = native.min(safe.w / image.w).min(safe.h / image.h).max(0.001);
        Self { origin: Point::default(), scale }.pan(Point::default(), image, view)
    }

    pub fn pixel(self, p: Point) -> Point {
        pt((p.x - self.origin.x) / self.scale, (p.y - self.origin.y) / self.scale)
    }

    pub fn projected(self, image: Rect) -> Rect {
        image.scaled(self.scale).translate(self.origin.x, self.origin.y)
    }

    /// Keep the image point under the fingers stationary where possible.
    pub fn zoom(self, factor: f64, anchor: Point, image: Rect, view: Rect) -> Self {
        let pixel = self.pixel(anchor);
        let scale = (self.scale * factor).clamp(Self::fit(image, view, 1.0).scale * 0.25, 32.0);
        let origin = anchor.offset(-pixel.x * scale, -pixel.y * scale);
        Self { origin, scale }.pan(Point::default(), image, view)
    }

    pub fn pan(mut self, delta: Point, image: Rect, view: Rect) -> Self {
        let r = self.projected(image);
        let align = |position: f64, length: f64, available: f64| {
            if length <= available {
                (available - length) / 2.0
            } else {
                position.clamp(available - length - 16.0, 16.0)
            }
        };
        self.origin =
            self.origin.offset(align(r.x + delta.x, r.w, view.w) - r.x, align(r.y + delta.y, r.h, view.h) - r.y);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_stay_on_the_chosen_screen() {
        let screen = rect(-1200.0, -200.0, 1200.0, 900.0);
        let size = Size { w: 190.0, h: 44.0 };
        for p in [pt(-1200.0, -200.0), pt(-1.0, 699.0), pt(-1199.0, 680.0)] {
            let label = dimension_label(p, screen, size);
            assert_eq!(label.intersect(&screen), label);
            assert!(!label.inset(-10.0).contains(p));
        }
        let near = rect(-450.0, 450.0, 500.0, 240.0);
        let r = popup(near, screen, size);
        assert!(r.bottom() < near.y);
        assert_eq!(r.intersect(&screen), r);
        assert_eq!(popup(screen, screen, size).bottom(), 690.0);
    }

    #[test]
    fn zoom_anchors_in_original_pixels_and_pan_stops_at_edges() {
        let crop = rect(30.0, 40.0, 1600.0, 800.0);
        let view = rect(0.0, 0.0, 832.0, 432.0);
        let v = Viewport::fit(crop, view, 0.5);
        assert_eq!(v.pixel(view.center()), crop.center());
        let p = pt(140.0, 210.0);
        let z = v.zoom(4.0, p, crop, view);
        assert_eq!(v.pixel(p), z.pixel(p));
        assert_eq!(z.pan(pt(-1e5, 0.0), crop, view).projected(crop).right(), 816.0);
    }
}
