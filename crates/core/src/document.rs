//! A snip that is open in the editor: the original pixels, plus the edits.
//!
//! Nothing changes the original. Crop and annotations are kept as data, so every
//! step can be undone. Coordinates are pixels of the original image.

use crate::color::rgb;
use crate::draw::{self, Op, Path, TextRun};
use crate::geometry::{Grip, Point, Rect, Size, rect};
use crate::{Bitmap, Color, IRect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

pub type ItemId = u64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub color: Color,
    /// Line width in points. Text size follows from it.
    pub width: f64,
}

impl Default for Style {
    fn default() -> Style {
        Style { color: rgb(0xff3b30), width: 4.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Arrow {
        from: Point,
        to: Point,
    },
    Box(Rect),
    Pen(Vec<Point>),
    Highlighter(Vec<Point>),
    /// `size` is measured by the app, which owns the fonts.
    Text {
        at: Point,
        text: String,
        size: Size,
    },
    /// Hides what is below it.
    Pixelate(Rect),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub shape: Shape,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq)]
struct State {
    items: Vec<Item>,
    crop: Rect,
}

/// A point on a selected item that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    Start,
    End,
    Grip(Grip),
}

pub struct Document {
    base: Arc<Bitmap>,
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
    next_id: ItemId,
    /// Pixelated areas, rebuilt only when one changes.
    patches: RefCell<HashMap<IRect, Arc<Bitmap>>>,
}

/// How much wider the highlighter is than a pen of the same size.
const HIGHLIGHTER: f64 = 4.0;

impl Document {
    pub fn new(base: Arc<Bitmap>) -> Document {
        let state = State { items: vec![], crop: base.bounds() };
        Document { base, state, undo: vec![], redo: vec![], next_id: 1, patches: Default::default() }
    }

    pub fn base(&self) -> &Arc<Bitmap> {
        &self.base
    }

    pub fn items(&self) -> &[Item] {
        &self.state.items
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.state.items.iter().find(|i| i.id == id)
    }

    /// The part of the image that will be copied.
    pub fn crop(&self) -> Rect {
        self.state.crop
    }

    /// Pixels per point.
    pub fn scale(&self) -> f64 {
        self.base.scale
    }

    // ---- Undo ------------------------------------------------------------

    /// Records an undo step. Call once before a change or a drag, not on every
    /// movement in it.
    pub fn checkpoint(&mut self) {
        self.undo.push(self.state.clone());
        self.redo.clear();
    }

    /// Drops the last checkpoint if nothing changed since, for clicks that
    /// turned out not to be edits.
    pub fn settle(&mut self) {
        if self.undo.last() == Some(&self.state) {
            self.undo.pop();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.state, s));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.state, s));
        true
    }

    // ---- Editing ---------------------------------------------------------

    pub fn add(&mut self, shape: Shape, style: Style) -> ItemId {
        let id = self.next_id;
        self.next_id += 1;
        self.state.items.push(Item { id, shape, style });
        id
    }

    pub fn update(&mut self, id: ItemId, f: impl FnOnce(&mut Item)) {
        if let Some(i) = self.state.items.iter_mut().find(|i| i.id == id) {
            f(i);
        }
    }

    pub fn remove(&mut self, id: ItemId) {
        self.state.items.retain(|i| i.id != id);
    }

    pub fn translate(&mut self, id: ItemId, dx: f64, dy: f64) {
        let mv = |p: &mut Point| *p = p.offset(dx, dy);
        self.update(id, |i| match &mut i.shape {
            Shape::Arrow { from, to } => {
                mv(from);
                mv(to);
            }
            Shape::Box(r) | Shape::Pixelate(r) => *r = r.translate(dx, dy),
            Shape::Pen(p) | Shape::Highlighter(p) => p.iter_mut().for_each(mv),
            Shape::Text { at, .. } => mv(at),
        });
    }

    pub fn set_crop(&mut self, r: Rect) {
        let r = r.rounded().intersect(&self.base.bounds());
        if r.w >= 1.0 && r.h >= 1.0 {
            self.state.crop = r;
        }
    }

    /// Whether a finished drag is big enough to keep. Stops stray clicks from
    /// leaving invisible items behind.
    pub fn is_worth_keeping(&self, id: ItemId) -> bool {
        let min = 3.0 * self.scale();
        self.item(id).is_some_and(|i| match &i.shape {
            Shape::Arrow { from, to } => from.distance(*to) >= min,
            Shape::Box(r) | Shape::Pixelate(r) => r.w.max(r.h) >= min,
            Shape::Text { text, .. } => !text.trim().is_empty(),
            Shape::Pen(p) | Shape::Highlighter(p) => !p.is_empty(),
        })
    }

    fn line_width(&self, s: &Style) -> f64 {
        s.width * self.scale()
    }

    /// Font size in image pixels.
    pub fn font_size(&self, s: &Style) -> f64 {
        (10.0 + s.width * 3.0) * self.scale()
    }

    // ---- Picking ---------------------------------------------------------

    pub fn bounds(&self, i: &Item) -> Rect {
        match &i.shape {
            Shape::Arrow { from, to } => draw::arrow(*from, *to, self.line_width(&i.style)).bounds(),
            Shape::Box(r) | Shape::Pixelate(r) => *r,
            Shape::Pen(p) | Shape::Highlighter(p) => Path::smooth(p).bounds(),
            Shape::Text { at, size, .. } => rect(at.x, at.y, size.w, size.h),
        }
    }

    /// The topmost item within `slop` pixels of `p`.
    pub fn hit(&self, p: Point, slop: f64) -> Option<ItemId> {
        self.state.items.iter().rev().find(|i| self.hits(i, p, slop)).map(|i| i.id)
    }

    fn hits(&self, i: &Item, p: Point, slop: f64) -> bool {
        let width = self.line_width(&i.style);
        let near = |pts: &[Point], reach: f64| {
            pts.windows(2).any(|w| p.distance_to_segment(w[0], w[1]) <= reach)
                || pts.first().is_some_and(|f| f.distance(p) <= reach)
        };
        match &i.shape {
            Shape::Arrow { from, to } => p.distance_to_segment(*from, *to) <= width + slop,
            Shape::Pen(pts) => near(pts, width / 2.0 + slop),
            Shape::Highlighter(pts) => near(pts, width * HIGHLIGHTER / 2.0 + slop),
            // A box is only its edge, so what is inside stays reachable.
            Shape::Box(r) => {
                let reach = width / 2.0 + slop;
                r.inset(-reach).contains(p) && !r.inset(reach).contains(p)
            }
            Shape::Text { .. } | Shape::Pixelate(_) => self.bounds(i).inset(-slop).contains(p),
        }
    }

    pub fn handles(&self, id: ItemId) -> Vec<(Handle, Point)> {
        match self.item(id).map(|i| &i.shape) {
            Some(Shape::Arrow { from, to }) => vec![(Handle::Start, *from), (Handle::End, *to)],
            Some(Shape::Box(r) | Shape::Pixelate(r)) => {
                Grip::ALL.iter().map(|g| (Handle::Grip(*g), g.position(r))).collect()
            }
            _ => vec![],
        }
    }

    pub fn handle_at(&self, id: ItemId, p: Point, reach: f64) -> Option<Handle> {
        let mut near: Vec<_> = self.handles(id).into_iter().map(|(h, at)| (h, at.distance(p))).collect();
        near.retain(|(_, d)| *d <= reach);
        near.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).map(|h| h.0)
    }

    /// Moves a handle to `p`. `constrain` (Shift) snaps arrows to 45 degrees and
    /// keeps boxes square. `original` is the shape when the drag began.
    pub fn drag_handle(&mut self, id: ItemId, h: Handle, original: &Shape, p: Point, constrain: bool) {
        self.update(id, |i| match (&mut i.shape, original, h) {
            (Shape::Arrow { from, .. }, Shape::Arrow { to: fixed, .. }, Handle::Start) => {
                *from = if constrain { p.snapped_to_45(*fixed) } else { p }
            }
            (Shape::Arrow { to, .. }, Shape::Arrow { from: fixed, .. }, Handle::End) => {
                *to = if constrain { p.snapped_to_45(*fixed) } else { p }
            }
            (Shape::Box(r) | Shape::Pixelate(r), Shape::Box(r0) | Shape::Pixelate(r0), Handle::Grip(g)) => {
                *r = g.drag(r0, p, constrain)
            }
            _ => {}
        });
    }

    // ---- Painting --------------------------------------------------------

    /// Everything on top of the original image, bottom to top. Pixelated areas
    /// come first, so they never cover an annotation.
    pub fn ops(&self) -> Vec<Op> {
        let mut ops = Vec::new();
        let mut live = Vec::new();
        for i in &self.state.items {
            if let Shape::Pixelate(area) = &i.shape
                && let Some(r) = self.base.clip(area)
            {
                live.push(r);
                let mut cache = self.patches.borrow_mut();
                let image = cache.entry(r).or_insert_with(|| Arc::new(self.base.pixelated(r))).clone();
                let at = rect(r.x as f64, r.y as f64, r.w as f64, r.h as f64);
                ops.push(Op::Image { image, at });
            }
        }
        // A drag makes a new area on every step. Keep only the ones in use.
        self.patches.borrow_mut().retain(|k, _| live.contains(k));
        for i in &self.state.items {
            let (color, width) = (i.style.color, self.line_width(&i.style));
            ops.push(match &i.shape {
                Shape::Pixelate(_) => continue,
                Shape::Arrow { from, to } => Op::Fill { path: draw::arrow(*from, *to, width), color },
                Shape::Box(r) => Op::Stroke { path: Path::rounded_rect(r, width * 0.75), color, width },
                Shape::Pen(p) => Op::Stroke { path: Path::smooth(p), color, width },
                Shape::Highlighter(p) => Op::Highlight {
                    path: Path::smooth(p),
                    color: color.with_alpha(0.5),
                    width: width * HIGHLIGHTER,
                    on_dark: self.is_dark_under(p),
                },
                Shape::Text { at, text, .. } => Op::Text(TextRun {
                    text: text.clone(),
                    at: *at,
                    size: self.font_size(&i.style),
                    color,
                    outline: color.ink().with_alpha(0.55),
                }),
            });
        }
        ops
    }
}

impl Document {
    /// Whether the image below a stroke is mostly dark.
    fn is_dark_under(&self, points: &[Point]) -> bool {
        let below = points.iter().filter_map(|p| self.base.pixel(p.x as usize, p.y as usize));
        let (sum, n) = below.fold((0.0, 0), |(s, n), c| (s + c.luminance(), n + 1));
        n > 0 && sum / (n as f64) < 0.18
    }
}

/// Adds a freehand point, skipping ones too close to matter. `straight` (Shift)
/// draws one straight line from the first point.
pub fn extend_stroke(points: &mut Vec<Point>, p: Point, scale: f64, straight: bool) {
    match points.first().copied() {
        Some(first) if straight => *points = vec![first, p.snapped_to_45(first)],
        _ if points.last().is_none_or(|l| l.distance(p) >= 1.5 * scale) => points.push(p),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::pt;

    fn doc() -> Document {
        Document::new(Arc::new(Bitmap::from_rgba(400, 300, 2.0, vec![200; 400 * 300 * 4])))
    }

    fn arrow(d: &mut Document) -> ItemId {
        d.add(Shape::Arrow { from: pt(10.0, 10.0), to: pt(110.0, 10.0) }, Style::default())
    }

    #[test]
    fn undo_and_redo_walk_the_edits() {
        let mut d = doc();
        d.checkpoint();
        let a = arrow(&mut d);
        d.checkpoint();
        d.set_crop(rect(0.0, 0.0, 100.0, 100.0));
        assert!(d.undo());
        assert_eq!((d.crop().w, d.items().len()), (400.0, 1));
        assert!(d.undo());
        assert!(d.items().is_empty() && !d.undo());
        assert!(d.redo() && d.redo() && !d.redo());
        assert_eq!((d.crop().w, d.item(a).is_some()), (100.0, true));
        d.undo();
        d.checkpoint();
        assert!(!d.can_redo(), "a new edit drops the redo branch");
    }

    #[test]
    fn a_click_that_changes_nothing_leaves_no_undo_step() {
        let mut d = doc();
        d.checkpoint();
        d.settle();
        assert!(!d.can_undo());
    }

    #[test]
    fn a_box_is_hit_on_its_edge_and_the_top_item_wins() {
        let mut d = doc();
        let r = d.add(Shape::Box(rect(100.0, 100.0, 100.0, 100.0)), Style::default());
        assert_eq!(d.hit(pt(100.0, 150.0), 2.0), Some(r));
        assert_eq!(d.hit(pt(150.0, 150.0), 2.0), None);
        arrow(&mut d);
        let top = arrow(&mut d);
        assert_eq!(d.hit(pt(50.0, 10.0), 2.0), Some(top));
    }

    #[test]
    fn pixelated_areas_paint_first_and_are_cached() {
        let mut d = doc();
        arrow(&mut d);
        d.add(Shape::Pixelate(rect(-20.0, 0.0, 60.0, 40.0)), Style::default());
        let (a, b) = (d.ops(), d.ops());
        let Op::Image { image, at } = &a[0] else { panic!("pixelation must come first") };
        assert_eq!(*at, rect(0.0, 0.0, 40.0, 40.0), "clipped to the image");
        let Op::Image { image: again, .. } = &b[0] else { panic!() };
        assert!(Arc::ptr_eq(image, again));
    }

    #[test]
    fn dragging_a_handle_uses_the_original_shape() {
        let mut d = doc();
        let r = d.add(Shape::Box(rect(100.0, 100.0, 50.0, 50.0)), Style::default());
        let orig = d.item(r).unwrap().shape.clone();
        let h = d.handle_at(r, pt(151.0, 149.0), 8.0).unwrap();
        d.drag_handle(r, h, &orig, pt(50.0, 50.0), false);
        d.drag_handle(r, h, &orig, pt(200.0, 180.0), false);
        assert_eq!(d.item(r).unwrap().shape, Shape::Box(rect(100.0, 100.0, 100.0, 80.0)));
    }

    #[test]
    fn the_highlighter_shows_on_dark_and_light() {
        for (grey, dark) in [(20, true), (240, false)] {
            let mut d = Document::new(Arc::new(Bitmap::from_rgba(50, 50, 1.0, [grey, grey, grey, 255].repeat(2500))));
            d.add(Shape::Highlighter(vec![pt(5.0, 5.0), pt(40.0, 5.0)]), Style::default());
            assert!(matches!(d.ops()[0], Op::Highlight { on_dark, .. } if on_dark == dark));
        }
    }

    #[test]
    fn stray_clicks_are_not_kept() {
        let mut d = doc();
        let a = d.add(Shape::Arrow { from: pt(5.0, 5.0), to: pt(6.0, 5.0) }, Style::default());
        let t = d.add(Shape::Text { at: pt(0.0, 0.0), text: "  ".into(), size: Size::default() }, Style::default());
        assert!(!d.is_worth_keeping(a) && !d.is_worth_keeping(t));
    }
}
