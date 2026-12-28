//! Marks that the user draws over the screen while it is recorded. All points
//! are those of the screen.

use crate::document::extend_stroke;
use crate::draw::{Path, arrow};
use crate::geometry::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Circle,
    Box,
    Pen,
}

/// Width of the lines. Bold, because many people watch a video in a small window.
pub const WIDTH: f64 = 5.0;

/// One mark, from the press to the release.
pub struct Mark {
    tool: Tool,
    /// All the way for the pen. For the rest only where it starts and ends.
    points: Vec<Point>,
}

impl Mark {
    pub fn new(tool: Tool, at: Point) -> Mark {
        Mark { tool, points: vec![at] }
    }

    /// `constrain` (Shift) works as in the editor: straight arrows and lines, round
    /// circles, square boxes.
    pub fn drag(&mut self, p: Point, constrain: bool) {
        let from = self.points[0];
        let to = match self.tool {
            Tool::Pen => return extend_stroke(&mut self.points, p, 1.0, constrain),
            _ if !constrain => p,
            Tool::Arrow => p.snapped_to_45(from),
            Tool::Circle | Tool::Box => p.squared(from),
        };
        self.points = vec![from, to];
    }

    /// Whether it is big enough to be meant. A click with the pen leaves a dot.
    pub fn is_worth_keeping(&self) -> bool {
        self.tool == Tool::Pen || self.points[0].distance(self.points[self.points.len() - 1]) >= 6.0
    }

    /// Its outline, and whether to fill that instead of drawing along it.
    pub fn path(&self) -> (Path, bool) {
        let (from, to) = (self.points[0], self.points[self.points.len() - 1]);
        let area = Rect::from_points(from, to);
        match self.tool {
            Tool::Arrow => (arrow(from, to, WIDTH * 1.4), true),
            Tool::Circle => (Path::ellipse(&area), false),
            Tool::Box => (Path::rounded_rect(&area, WIDTH), false),
            Tool::Pen => (Path::smooth(&self.points), false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{pt, rect};

    fn drawn(tool: Tool, to: Point, constrain: bool) -> Mark {
        let mut m = Mark::new(tool, pt(100.0, 100.0));
        m.drag(pt(400.0, 90.0), false); // on the way
        m.drag(to, constrain);
        m
    }

    #[test]
    fn a_mark_spans_the_drag_in_any_direction() {
        for tool in [Tool::Circle, Tool::Box] {
            let (path, filled) = drawn(tool, pt(40.0, 70.0), false).path();
            assert_eq!((path.bounds(), filled), (rect(40.0, 70.0, 60.0, 30.0), false));
            assert_eq!(drawn(tool, pt(40.0, 70.0), true).path().0.bounds(), rect(40.0, 40.0, 60.0, 60.0));
        }
        let (path, filled) = drawn(Tool::Arrow, pt(200.0, 104.0), true).path();
        assert!(filled && (path.bounds().right() - 200.0).abs() < 0.1 && path.bounds().center().y == 100.0);
    }

    #[test]
    fn the_pen_keeps_the_whole_way() {
        assert_eq!(drawn(Tool::Pen, pt(100.0, 300.0), false).path().0.0.len(), 3);
        assert_eq!(drawn(Tool::Pen, pt(100.0, 300.0), true).path().0.0.len(), 2, "one straight line");
    }

    #[test]
    fn stray_clicks_leave_nothing() {
        for tool in [Tool::Arrow, Tool::Circle, Tool::Box] {
            assert!(!Mark::new(tool, pt(5.0, 5.0)).is_worth_keeping());
            assert!(!drawn(tool, pt(103.0, 102.0), false).is_worth_keeping());
            assert!(drawn(tool, pt(100.0, 120.0), false).is_worth_keeping());
        }
        assert!(Mark::new(Tool::Pen, pt(5.0, 5.0)).is_worth_keeping(), "a dot");
    }
}
