//! The snip gesture: turns pointer and key events into something to capture.
//!
//! One gesture covers everything. A drag takes an area. A click takes the window
//! under the pointer, or the whole screen where there is no window. Return takes
//! the screen, Escape cancels. Coordinates are global screen points.

use crate::geometry::{Point, Rect, pt};

/// A drag shorter than this counts as a click.
const CLICK_SLOP: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub id: u32,
    pub frame: Rect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Keep the area square.
    pub shift: bool,
    /// Grow from the centre.
    pub option: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Area(Rect),
    Window(u32),
    /// Index into the screens passed to `Picker::new`.
    Screen(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// The button is down, but the pointer has not moved enough to be a drag.
    Pressed(Point),
    Drawing(Point),
}

pub struct Picker {
    screens: Vec<Rect>,
    /// Front to back.
    windows: Vec<Window>,
    phase: Phase,
    pointer: Point,
    moving: bool,
    area: Option<Rect>,
}

impl Picker {
    pub fn new(screens: Vec<Rect>, windows: Vec<Window>, pointer: Point) -> Picker {
        Picker { screens, windows, phase: Phase::Idle, pointer, moving: false, area: None }
    }

    pub fn pointer(&self) -> Point {
        self.pointer
    }

    /// The area being drawn.
    pub fn area(&self) -> Option<Rect> {
        self.area
    }

    /// The window a click would take. `None` during a drag.
    pub fn hovered(&self) -> Option<&Window> {
        let drawing = matches!(self.phase, Phase::Drawing(_));
        self.windows.iter().find(|w| !drawing && w.frame.contains(self.pointer))
    }

    pub fn screen_at(&self, p: Point) -> usize {
        self.screens.iter().position(|s| s.contains(p)).unwrap_or(0)
    }

    /// The whole screen under the pointer.
    pub fn screen(&self) -> Target {
        Target::Screen(self.screen_at(self.pointer))
    }

    pub fn press(&mut self, p: Point) {
        self.pointer = p;
        self.phase = Phase::Pressed(p);
    }

    pub fn moved(&mut self, p: Point, m: Modifiers) {
        let (dx, dy) = (p.x - self.pointer.x, p.y - self.pointer.y);
        self.pointer = p;
        match self.phase {
            Phase::Pressed(start) if start.distance(p) >= CLICK_SLOP => self.draw(start, m),
            Phase::Drawing(anchor) if self.moving => {
                self.phase = Phase::Drawing(anchor.offset(dx, dy));
                let screen = self.screens[self.screen_at(anchor)];
                self.area = self.area.map(|a| a.translate(dx, dy).moved_inside(&screen));
            }
            Phase::Drawing(anchor) => self.draw(anchor, m),
            _ => {}
        }
    }

    fn draw(&mut self, anchor: Point, m: Modifiers) {
        self.phase = Phase::Drawing(anchor);
        let mut p = self.pointer;
        if m.shift {
            let side = (p.x - anchor.x).abs().max((p.y - anchor.y).abs());
            p = pt(anchor.x + side.copysign(p.x - anchor.x), anchor.y + side.copysign(p.y - anchor.y));
        }
        let r = if m.option {
            Rect::from_points(p, pt(2.0 * anchor.x - p.x, 2.0 * anchor.y - p.y))
        } else {
            Rect::from_points(anchor, p)
        };
        self.area = Some(r.rounded().intersect(&self.screens[self.screen_at(anchor)]));
    }

    /// Ends the gesture. `None` means the drag closed on nothing: carry on.
    pub fn release(&mut self, p: Point) -> Option<Target> {
        self.pointer = p;
        self.moving = false;
        let was = std::mem::replace(&mut self.phase, Phase::Idle);
        let area = self.area.take();
        match was {
            Phase::Pressed(_) => Some(self.hovered().map_or(self.screen(), |w| Target::Window(w.id))),
            Phase::Drawing(_) => area.filter(|a| a.w >= 1.0 && a.h >= 1.0).map(Target::Area),
            Phase::Idle => None,
        }
    }

    /// Holding space during a drag moves the area instead of resizing it.
    pub fn set_moving(&mut self, on: bool) {
        self.moving = on && matches!(self.phase, Phase::Drawing(_));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::rect;

    const NONE: Modifiers = Modifiers { shift: false, option: false };

    fn picker() -> Picker {
        Picker::new(
            vec![rect(0.0, 0.0, 1000.0, 800.0), rect(1000.0, 0.0, 500.0, 500.0)],
            vec![
                Window { id: 1, frame: rect(100.0, 100.0, 200.0, 200.0) },
                Window { id: 2, frame: rect(50.0, 50.0, 600.0, 600.0) },
            ],
            pt(0.0, 0.0),
        )
    }

    fn drag(a: Point, b: Point, m: Modifiers) -> Option<Target> {
        let mut p = picker();
        p.press(a);
        p.moved(b, m);
        p.release(b)
    }

    #[test]
    fn a_click_takes_the_front_window() {
        let mut p = picker();
        p.moved(pt(150.0, 150.0), NONE);
        assert_eq!(p.hovered().unwrap().id, 1);
        p.press(pt(150.0, 150.0));
        p.moved(pt(151.0, 151.0), NONE);
        assert_eq!(p.release(pt(151.0, 151.0)), Some(Target::Window(1)));
    }

    #[test]
    fn a_click_on_the_desktop_takes_that_screen() {
        let mut p = picker();
        p.press(pt(1200.0, 100.0));
        assert_eq!(p.release(pt(1200.0, 100.0)), Some(Target::Screen(1)));
    }

    #[test]
    fn a_drag_takes_an_area_in_any_direction() {
        let got = drag(pt(300.0, 300.0), pt(100.0, 200.0), NONE);
        assert_eq!(got, Some(Target::Area(rect(100.0, 200.0, 200.0, 100.0))));
    }

    #[test]
    fn an_area_never_leaves_the_screen_it_started_on() {
        let got = drag(pt(900.0, 700.0), pt(1300.0, 900.0), NONE);
        assert_eq!(got, Some(Target::Area(rect(900.0, 700.0, 100.0, 100.0))));
    }

    #[test]
    fn shift_is_square_and_option_grows_from_the_centre() {
        let got = drag(pt(100.0, 100.0), pt(150.0, 120.0), Modifiers { shift: true, ..NONE });
        assert_eq!(got, Some(Target::Area(rect(100.0, 100.0, 50.0, 50.0))));
        let got = drag(pt(100.0, 100.0), pt(150.0, 120.0), Modifiers { option: true, ..NONE });
        assert_eq!(got, Some(Target::Area(rect(50.0, 80.0, 100.0, 40.0))));
    }

    #[test]
    fn space_moves_the_area_mid_drag() {
        let mut p = picker();
        p.press(pt(100.0, 100.0));
        p.moved(pt(200.0, 200.0), NONE);
        p.set_moving(true);
        p.moved(pt(220.0, 230.0), NONE);
        p.set_moving(false);
        assert_eq!(p.area(), Some(rect(120.0, 130.0, 100.0, 100.0)));
        // Drawing carries on from the moved corner.
        p.moved(pt(240.0, 230.0), NONE);
        assert_eq!(p.area(), Some(rect(120.0, 130.0, 120.0, 100.0)));
    }

    #[test]
    fn a_drag_that_closes_on_nothing_captures_nothing() {
        let mut p = picker();
        p.press(pt(100.0, 100.0));
        p.moved(pt(200.0, 200.0), NONE);
        p.moved(pt(100.0, 200.0), NONE);
        assert_eq!(p.release(pt(100.0, 200.0)), None);
        assert_eq!(p.area(), None);
    }
}
