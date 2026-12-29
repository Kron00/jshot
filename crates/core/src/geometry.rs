//! Points, sizes and rectangles. The origin is top-left and y grows downwards.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub const fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

pub const fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

impl Point {
    pub fn offset(self, dx: f64, dy: f64) -> Point {
        pt(self.x + dx, self.y + dy)
    }

    pub fn distance(self, other: Point) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn lerp(self, other: Point, t: f64) -> Point {
        pt(self.x + (other.x - self.x) * t, self.y + (other.y - self.y) * t)
    }

    /// Distance to the segment `a`-`b`.
    pub fn distance_to_segment(self, a: Point, b: Point) -> f64 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        if len2 == 0.0 {
            return self.distance(a);
        }
        let t = (((self.x - a.x) * dx + (self.y - a.y) * dy) / len2).clamp(0.0, 1.0);
        self.distance(a.lerp(b, t))
    }

    /// The corner of a square that starts at `o` and is as big as the longer side.
    pub fn squared(self, o: Point) -> Point {
        let (x, y) = (self.x - o.x, self.y - o.y);
        let side = x.abs().max(y.abs());
        pt(o.x + side.copysign(x), o.y + side.copysign(y))
    }

    /// Snaps the direction from `anchor` to the nearest multiple of 45 degrees.
    pub fn snapped_to_45(self, anchor: Point) -> Point {
        let step = std::f64::consts::FRAC_PI_4;
        let (dx, dy) = (self.x - anchor.x, self.y - anchor.y);
        let angle = (dy.atan2(dx) / step).round() * step;
        // Project on the snapped direction so the end stays under the pointer.
        let len = dx * angle.cos() + dy * angle.sin();
        pt(anchor.x + angle.cos() * len, anchor.y + angle.sin() * len)
    }
}

impl Rect {
    pub fn from_points(a: Point, b: Point) -> Rect {
        rect(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn center(&self) -> Point {
        pt(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    pub fn inset(&self, d: f64) -> Rect {
        rect(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }

    pub fn translate(&self, dx: f64, dy: f64) -> Rect {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub fn scaled(&self, k: f64) -> Rect {
        rect(self.x * k, self.y * k, self.w * k, self.h * k)
    }

    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        rect(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    /// The overlap, or an empty rectangle if there is none.
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        rect(x, y, (r - x).max(0.0), (b - y).max(0.0))
    }

    /// Moves the rectangle, without resizing it, so that it fits inside `outer`.
    pub fn moved_inside(&self, outer: &Rect) -> Rect {
        let x = self.x.min(outer.right() - self.w).max(outer.x);
        let y = self.y.min(outer.bottom() - self.h).max(outer.y);
        rect(x, y, self.w, self.h)
    }

    /// Whole-pixel rectangle that covers this one.
    pub fn rounded(&self) -> Rect {
        let (x, y) = (self.x.round(), self.y.round());
        rect(x, y, self.right().round() - x, self.bottom().round() - y)
    }
}

/// The eight grips around a rectangle, clockwise from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Grip {
    pub const ALL: [Grip; 8] = [
        Grip::TopLeft,
        Grip::Top,
        Grip::TopRight,
        Grip::Right,
        Grip::BottomRight,
        Grip::Bottom,
        Grip::BottomLeft,
        Grip::Left,
    ];

    /// (-1, 0, 1) for each axis: which edges this grip drags.
    fn axes(self) -> (i8, i8) {
        match self {
            Grip::TopLeft => (-1, -1),
            Grip::Top => (0, -1),
            Grip::TopRight => (1, -1),
            Grip::Right => (1, 0),
            Grip::BottomRight => (1, 1),
            Grip::Bottom => (0, 1),
            Grip::BottomLeft => (-1, 1),
            Grip::Left => (-1, 0),
        }
    }

    pub fn position(self, r: &Rect) -> Point {
        let (ax, ay) = self.axes();
        let c = r.center();
        pt(c.x + ax as f64 * r.w / 2.0, c.y + ay as f64 * r.h / 2.0)
    }

    /// The grip within `tolerance` of `p`. Corners win over edges.
    pub fn at(r: &Rect, p: Point, tolerance: f64) -> Option<Grip> {
        let near = |g: &Grip| g.position(r).distance(p) <= tolerance;
        let corner = Grip::ALL.into_iter().step_by(2).find(near);
        corner.or_else(|| Grip::ALL.into_iter().skip(1).step_by(2).find(near)).or_else(|| {
            // Anywhere along an edge also works, which makes thin targets easy to hit.
            let within_x = p.x > r.x && p.x < r.right();
            let within_y = p.y > r.y && p.y < r.bottom();
            let half = tolerance / 2.0;
            if within_x && (p.y - r.y).abs() <= half {
                Some(Grip::Top)
            } else if within_x && (p.y - r.bottom()).abs() <= half {
                Some(Grip::Bottom)
            } else if within_y && (p.x - r.x).abs() <= half {
                Some(Grip::Left)
            } else if within_y && (p.x - r.right()).abs() <= half {
                Some(Grip::Right)
            } else {
                None
            }
        })
    }

    /// Resizes `r` by moving this grip to `p`. `square` keeps corner drags 1:1.
    pub fn drag(self, r: &Rect, p: Point, square: bool) -> Rect {
        let (ax, ay) = self.axes();
        let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.right(), r.bottom());
        let mut p = p;
        if square && ax != 0 && ay != 0 {
            let anchor = pt(if ax < 0 { x1 } else { x0 }, if ay < 0 { y1 } else { y0 });
            let side = (p.x - anchor.x).abs().max((p.y - anchor.y).abs());
            p = pt(anchor.x + side * ax as f64, anchor.y + side * ay as f64);
        }
        match ax {
            -1 => x0 = p.x,
            1 => x1 = p.x,
            _ => {}
        }
        match ay {
            -1 => y0 = p.y,
            1 => y1 = p.y,
            _ => {}
        }
        Rect::from_points(pt(x0, y0), pt(x1, y1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_a_grip_past_the_opposite_edge_flips_the_rect() {
        let r = rect(10.0, 10.0, 20.0, 20.0);
        assert_eq!(Grip::Left.drag(&r, pt(40.0, 0.0), false), rect(30.0, 10.0, 10.0, 20.0));
    }

    #[test]
    fn square_corner_drag_keeps_the_opposite_corner_fixed() {
        let r = rect(10.0, 10.0, 20.0, 20.0);
        let s = Grip::TopLeft.drag(&r, pt(0.0, 5.0), true);
        assert_eq!(s, rect(0.0, 0.0, 30.0, 30.0));
    }

    #[test]
    fn snapping_keeps_the_end_under_the_pointer() {
        let p = pt(100.0, 7.0).snapped_to_45(pt(0.0, 0.0));
        assert!((p.x - 100.0).abs() < 1e-9 && p.y.abs() < 1e-9);
    }

    #[test]
    fn corners_win_over_edges() {
        let r = rect(0.0, 0.0, 10.0, 10.0);
        assert_eq!(Grip::at(&r, pt(1.0, 1.0), 6.0), Some(Grip::TopLeft));
        assert_eq!(Grip::at(&rect(0.0, 0.0, 100.0, 100.0), pt(30.0, 1.0), 6.0), Some(Grip::Top));
        assert_eq!(Grip::at(&rect(0.0, 0.0, 100.0, 100.0), pt(50.0, 50.0), 6.0), None);
    }
}
