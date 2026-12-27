//! What to paint, as plain data. The app replays these operations into a
//! CoreGraphics context, both on screen and when exporting, so the file always
//! matches the canvas.

use crate::geometry::{Point, Rect, pt, rect};
use crate::{Bitmap, Color};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path(pub Vec<Seg>);

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Fill {
        path: Path,
        color: Color,
    },
    /// Round caps and joins.
    Stroke {
        path: Path,
        color: Color,
        width: f64,
    },
    /// Flat caps. On a light background it darkens what is below, as a real
    /// highlighter does. On a dark one that would not show, so it lightens.
    Highlight {
        path: Path,
        color: Color,
        width: f64,
        on_dark: bool,
    },
    Text(TextRun),
    /// Pixels that replace what is below.
    Image {
        image: Arc<Bitmap>,
        at: Rect,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    /// Top-left of the text block.
    pub at: Point,
    pub size: f64,
    pub color: Color,
    /// A soft outline that keeps text readable on any background.
    pub outline: Color,
}

/// Cubic Bezier constant for a quarter circle.
const K: f64 = 0.552_284_75;

impl Path {
    pub fn line(a: Point, b: Point) -> Path {
        Path(vec![Seg::Move(a), Seg::Line(b)])
    }

    pub fn polygon(points: &[Point]) -> Path {
        let mut v: Vec<Seg> = points.iter().map(|p| Seg::Line(*p)).collect();
        if let Some(first) = points.first() {
            v[0] = Seg::Move(*first);
            v.push(Seg::Close);
        }
        Path(v)
    }

    pub fn ellipse(r: &Rect) -> Path {
        rounded(r, r.w / 2.0, r.h / 2.0)
    }

    pub fn rounded_rect(r: &Rect, radius: f64) -> Path {
        let k = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        if k == 0.0 {
            return Path::polygon(&[pt(r.x, r.y), pt(r.right(), r.y), pt(r.right(), r.bottom()), pt(r.x, r.bottom())]);
        }
        rounded(r, k, k)
    }

    /// A smooth curve through freehand points.
    pub fn smooth(points: &[Point]) -> Path {
        let Some(&first) = points.first() else { return Path::default() };
        let mut v = vec![Seg::Move(first)];
        if points.len() < 3 {
            // A single point still leaves a dot, because caps are round.
            v.push(Seg::Line(*points.last().unwrap()));
            return Path(v);
        }
        // Catmull-Rom through the points, written as Bezier curves.
        let at = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
        for i in 0..points.len() as isize - 1 {
            let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            v.push(Seg::Curve(
                pt(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0),
                pt(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0),
                p2,
            ));
        }
        Path(v)
    }

    /// A box around every point, control points included.
    pub fn bounds(&self) -> Rect {
        let mut pts = self.0.iter().flat_map(|s| match *s {
            Seg::Move(p) | Seg::Line(p) => vec![p],
            Seg::Curve(a, b, c) => vec![a, b, c],
            Seg::Close => vec![],
        });
        let Some(f) = pts.next() else { return Rect::default() };
        let (a, b) = pts.fold((f, f), |(a, b), p| (pt(a.x.min(p.x), a.y.min(p.y)), pt(b.x.max(p.x), b.y.max(p.y))));
        Rect::from_points(a, b)
    }
}

fn rounded(r: &Rect, rx: f64, ry: f64) -> Path {
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let (kx, ky) = (rx * (1.0 - K), ry * (1.0 - K));
    Path(vec![
        Seg::Move(pt(x0 + rx, y0)),
        Seg::Line(pt(x1 - rx, y0)),
        Seg::Curve(pt(x1 - kx, y0), pt(x1, y0 + ky), pt(x1, y0 + ry)),
        Seg::Line(pt(x1, y1 - ry)),
        Seg::Curve(pt(x1, y1 - ky), pt(x1 - kx, y1), pt(x1 - rx, y1)),
        Seg::Line(pt(x0 + rx, y1)),
        Seg::Curve(pt(x0 + kx, y1), pt(x0, y1 - ky), pt(x0, y1 - ry)),
        Seg::Line(pt(x0, y0 + ry)),
        Seg::Curve(pt(x0, y0 + ky), pt(x0 + kx, y0), pt(x0 + rx, y0)),
        Seg::Close,
    ])
}

/// A solid arrow: a shaft that widens towards a swept-back head.
pub fn arrow(from: Point, to: Point, width: f64) -> Path {
    let len = from.distance(to);
    if len < 0.5 {
        return Path::ellipse(&rect(from.x - width / 2.0, from.y - width / 2.0, width, width));
    }
    let (ux, uy) = ((to.x - from.x) / len, (to.y - from.y) / len);
    // Short arrows shrink their head instead of turning into a blob.
    let head = (width * 4.6).min(len * 0.75);
    let half_head = head * 0.46;
    let neck = head * 0.84;
    let shaft = (width * 0.62).min(half_head * 0.6);
    let tail = shaft * 0.45;
    let at = |along: f64, side: f64| pt(from.x + ux * along - uy * side, from.y + uy * along + ux * side);
    Path::polygon(&[
        at(0.0, -tail),
        at(len - neck, -shaft),
        at(len - head, -half_head),
        at(len, 0.0),
        at(len - head, half_head),
        at(len - neck, shaft),
        at(0.0, tail),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_tip_is_exactly_at_the_target() {
        let p = arrow(pt(10.0, 10.0), pt(110.0, 10.0), 6.0);
        assert_eq!(p.0[3], Seg::Line(pt(110.0, 10.0)));
        let b = p.bounds();
        assert!((b.right() - 110.0).abs() < 1e-9 && (b.x - 10.0).abs() < 1e-9);
    }

    #[test]
    fn short_arrows_stay_in_proportion() {
        let b = arrow(pt(0.0, 0.0), pt(8.0, 0.0), 20.0).bounds();
        assert!(b.w <= 8.001 && b.h <= 8.0, "{b:?}");
        assert!(!arrow(pt(5.0, 5.0), pt(5.0, 5.0), 4.0).0.is_empty());
    }

    #[test]
    fn smooth_passes_through_every_point() {
        let pts = [pt(0.0, 0.0), pt(10.0, 5.0), pt(20.0, 0.0), pt(30.0, 9.0)];
        let ends: Vec<Point> =
            Path::smooth(&pts).0[1..].iter().map(|s| if let Seg::Curve(_, _, p) = s { *p } else { panic!() }).collect();
        assert_eq!(ends, pts[1..]);
        assert_eq!(Path::smooth(&[]).0.len(), 0);
        assert_eq!(Path::smooth(&pts[..1]).0.len(), 2);
    }

    #[test]
    fn rounded_rect_stays_inside_its_box() {
        let r = rect(5.0, 5.0, 40.0, 20.0);
        assert_eq!(Path::rounded_rect(&r, 100.0).bounds(), r);
        assert_eq!(Path::rounded_rect(&r, 0.0).bounds(), r);
        assert_eq!(Path::ellipse(&r).bounds(), r);
    }
}
