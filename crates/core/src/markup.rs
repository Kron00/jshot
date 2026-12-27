//! One editor gesture makes one undo step. All points are original image pixels.
use crate::document::{Document, Handle, ItemId, Shape, Style, extend_stroke};
use crate::geometry::{Point, Rect, Size, pt};
use crate::{Bitmap, color::rgb};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Arrow,
    Box,
    Pen,
    Highlighter,
    Text,
    Pixelate,
    Crop,
}

enum Drag {
    Draw(ItemId, Point),
    Crop(Point),
    Move(ItemId, Point),
    Resize(ItemId, Handle, Shape),
}

pub struct Markup {
    pub doc: Document,
    pub tool: Tool,
    pub selected: Option<ItemId>,
    pub crop_preview: Option<Rect>,
    ink: Style,
    marker: Style,
    drag: Option<Drag>,
    changed: bool,
}

impl Markup {
    pub fn new(base: Arc<Bitmap>) -> Self {
        Self {
            doc: Document::new(base),
            tool: Tool::Arrow,
            selected: None,
            crop_preview: None,
            ink: Style::default(),
            marker: Style { color: rgb(0xffcc00), width: 6.0 },
            drag: None,
            changed: false,
        }
    }

    pub fn choose(&mut self, tool: Tool) {
        self.finish();
        self.tool = tool;
        self.selected = None;
    }

    pub fn style(&self) -> Option<Style> {
        if let Some(i) = self.selected.and_then(|id| self.doc.item(id)) {
            return (!matches!(i.shape, Shape::Pixelate(_))).then_some(i.style);
        }
        match self.tool {
            Tool::Select | Tool::Pixelate | Tool::Crop => None,
            Tool::Highlighter => Some(self.marker),
            _ => Some(self.ink),
        }
    }

    pub fn restyle(&mut self, style: Style, measure: impl Fn(&str, f64) -> Size) {
        if self.style() == Some(style) {
            return;
        }
        let marker = if let Some(id) = self.selected {
            self.doc.checkpoint();
            let size = self.doc.font_size(&style);
            self.doc.update(id, |item| {
                item.style = style;
                if let Shape::Text { text, size: bounds, .. } = &mut item.shape {
                    *bounds = measure(text, size);
                }
            });
            matches!(self.doc.item(id).map(|i| &i.shape), Some(Shape::Highlighter(_)))
        } else {
            self.tool == Tool::Highlighter
        };
        if marker {
            self.marker = style;
        } else {
            self.ink = style;
        }
    }

    /// Returns a text item if AppKit should open its inline text editor.
    pub fn press(&mut self, p: Point, reach: f64, double: bool) -> Option<ItemId> {
        if let Some(id) = self.selected
            && let Some(handle) = self.doc.handle_at(id, p, reach)
        {
            self.drag = Some(Drag::Resize(id, handle, self.doc.item(id)?.shape.clone()));
            return None;
        }
        self.selected = None;
        if !self.doc.crop().contains(p) {
            return None;
        }
        let hit = self.doc.hit(p, reach * 0.6);
        if let Some(id) = hit
            && (double || self.tool == Tool::Text)
            && matches!(self.doc.item(id)?.shape, Shape::Text { .. })
        {
            self.doc.checkpoint();
            self.selected = Some(id);
            return Some(id);
        }
        let shape = match self.tool {
            Tool::Select => {
                self.selected = hit;
                self.drag = hit.map(|id| Drag::Move(id, p));
                return None;
            }
            Tool::Crop => {
                self.drag = Some(Drag::Crop(p));
                return None;
            }
            Tool::Arrow => Shape::Arrow { from: p, to: p },
            Tool::Box => Shape::Box(Rect::from_points(p, p)),
            Tool::Pixelate => Shape::Pixelate(Rect::from_points(p, p)),
            Tool::Pen => Shape::Pen(vec![p]),
            Tool::Highlighter => Shape::Highlighter(vec![p]),
            Tool::Text => Shape::Text { at: p, text: String::new(), size: Size::default() },
        };
        self.doc.checkpoint();
        let id = self.doc.add(shape, self.style().unwrap_or_default());
        self.selected = Some(id);
        if self.tool == Tool::Text {
            return Some(id);
        }
        self.drag = Some(Drag::Draw(id, p));
        None
    }

    pub fn set_text(&mut self, id: ItemId, value: String, bounds: Size) {
        self.doc.update(id, |i| {
            if let Shape::Text { text, size, .. } = &mut i.shape {
                *text = value;
                *size = bounds;
            }
        });
        self.keep(id);
        self.doc.settle();
    }

    pub fn drag(&mut self, p: Point, shift: bool) {
        let Some(drag) = &mut self.drag else { return };
        if !self.changed && matches!(drag, Drag::Resize(..) | Drag::Move(..)) {
            self.doc.checkpoint();
            self.changed = true;
        }
        let scale = self.doc.scale();
        match drag {
            Drag::Move(id, last) => {
                if p != *last {
                    self.doc.translate(*id, p.x - last.x, p.y - last.y);
                    *last = p;
                }
            }
            Drag::Resize(id, h, original) => self.doc.drag_handle(*id, *h, original, p, shift),
            Drag::Crop(start) => {
                self.crop_preview = Some(area(*start, p, shift).rounded().intersect(&self.doc.crop()));
            }
            Drag::Draw(id, start) => self.doc.update(*id, |i| match &mut i.shape {
                Shape::Arrow { from, to } => *to = if shift { p.snapped_to_45(*from) } else { p },
                Shape::Box(r) | Shape::Pixelate(r) => *r = area(*start, p, shift),
                Shape::Pen(points) | Shape::Highlighter(points) => extend_stroke(points, p, scale, shift),
                Shape::Text { .. } => unreachable!(),
            }),
        }
    }

    fn keep(&mut self, id: ItemId) {
        if !self.doc.is_worth_keeping(id) {
            self.doc.remove(id);
            self.selected = None;
        }
    }

    pub fn finish(&mut self) {
        match self.drag.take() {
            Some(Drag::Draw(id, _)) => {
                self.keep(id);
                self.doc.settle();
            }
            Some(Drag::Crop(_)) => {
                if let Some(r) = self.crop_preview.take()
                    && r.w >= 2.0
                    && r.h >= 2.0
                {
                    self.doc.checkpoint();
                    self.doc.set_crop(r);
                    self.doc.settle();
                    self.tool = Tool::Select;
                }
            }
            Some(Drag::Move(..) | Drag::Resize(..)) if self.changed => {
                self.doc.settle();
                self.changed = false;
            }
            _ => {}
        }
    }

    pub fn delete(&mut self) {
        if let Some(id) = self.selected.take() {
            self.doc.checkpoint();
            self.doc.remove(id);
        }
    }

    pub fn nudge(&mut self, by: Point) {
        if let Some(id) = self.selected {
            self.doc.checkpoint();
            self.doc.translate(id, by.x, by.y);
        }
    }
}

fn area(start: Point, mut p: Point, square: bool) -> Rect {
    if square {
        let (x, y) = (p.x - start.x, p.y - start.y);
        let side = x.abs().max(y.abs());
        p = pt(start.x + side.copysign(x), start.y + side.copysign(y));
    }
    Rect::from_points(start, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;

    fn editor() -> Markup {
        Markup::new(Arc::new(Bitmap::new(500, 400, 2.0)))
    }

    #[test]
    fn create_resize_and_move_are_separate_undo_steps() {
        let mut m = editor();
        m.choose(Tool::Box);
        m.press(pt(20.0, 10.0), 5.0, false);
        m.drag(pt(70.0, 30.0), true);
        m.finish();
        let id = m.selected.unwrap();
        let square = Shape::Box(rect(20.0, 10.0, 50.0, 50.0));
        assert_eq!(m.doc.item(id).unwrap().shape, square);
        m.press(pt(70.0, 60.0), 5.0, false);
        m.drag(pt(90.0, 80.0), false);
        m.finish();
        m.choose(Tool::Select);
        m.press(pt(20.0, 10.0), 5.0, false);
        m.drag(pt(30.0, 30.0), false);
        m.drag(pt(42.0, 30.0), false);
        m.finish();
        assert_eq!(m.doc.item(id).unwrap().shape, Shape::Box(rect(42.0, 30.0, 70.0, 70.0)));
        m.doc.undo();
        m.doc.undo();
        assert_eq!(m.doc.item(id).unwrap().shape, square);
        m.doc.undo();
        assert!(m.doc.items().is_empty());
    }

    #[test]
    fn crop_is_a_preview_until_release() {
        let mut m = editor();
        m.choose(Tool::Crop);
        m.press(pt(50.0, 40.0), 5.0, false);
        m.drag(pt(600.0, 250.0), false);
        assert_eq!(m.doc.crop().w, 500.0);
        m.finish();
        assert_eq!(m.doc.crop(), rect(50.0, 40.0, 450.0, 210.0));
        assert!(m.crop_preview.is_none());
        m.doc.undo();
        assert_eq!(m.doc.crop(), m.doc.base().bounds());
    }
}
