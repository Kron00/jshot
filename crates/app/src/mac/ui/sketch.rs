//! A clear sheet over the screen that is recorded, to draw on. It is a window like
//! any other, so the video shows what is on it. It takes the pointer, but leaves the
//! keyboard to the app in front.
use super::{floating, sys};
use jshot_core::color::rgb;
use jshot_core::hotkey::Hotkey;
use jshot_core::sketch::{Mark, Tool, WIDTH};
use jshot_core::{Color, Point};
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::*;
use std::cell::{Cell, RefCell};
use sys::hotkeys::{self, Slot};
use sys::render::{cg_color, cg_path};

struct Sheet {
    panel: Retained<NSPanel>,
    /// The edge and the ink of each.
    marks: Vec<[Retained<CAShapeLayer>; 2]>,
    /// The one under the pointer. Its layers are the last of `marks`.
    drawing: Option<Mark>,
}

thread_local! {
    static SHEET: RefCell<Option<Sheet>> = const { RefCell::new(None) };
    static TOOL: Cell<Tool> = const { Cell::new(Tool::Arrow) };
}

const RED: Color = rgb(0xf52c36);

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotSheet"]
    struct Paper;
    unsafe impl NSObjectProtocol for Paper {}
    impl Paper {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool { true }
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _: Option<&NSEvent>) -> bool { true }
        // `cursorUpdate:` never comes while another app is in front.
        #[unsafe(method(mouseMoved:))]
        fn moved(&self, _: &NSEvent) { NSCursor::crosshairCursor().set(); }
        #[unsafe(method(mouseDown:))]
        fn down(&self, e: &NSEvent) { self.begin(self.point(e)); }
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, e: &NSEvent) {
            self.go_on(self.point(e), e.modifierFlags().contains(NSEventModifierFlags::Shift));
        }
        #[unsafe(method(mouseUp:))]
        fn up(&self, _: &NSEvent) { finish(); }
    }
);

impl Paper {
    fn point(&self, e: &NSEvent) -> Point {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        jshot_core::geometry::pt(p.x, p.y)
    }

    fn begin(&self, p: Point) {
        finish();
        let mark = Mark::new(TOOL.get(), p);
        let (_, filled) = mark.path();
        let width = if filled { 0.0 } else { WIDTH };
        // A thin white edge keeps the red visible over text and dark backgrounds.
        let layers = [(Color::WHITE, width + 2.5), (RED, width)].map(|(color, width)| {
            let layer = CAShapeLayer::layer();
            let ink = cg_color(color);
            layer.setStrokeColor(Some(&ink));
            layer.setFillColor(filled.then_some(&*ink));
            layer.setLineWidth(width);
            unsafe {
                layer.setLineCap(kCALineCapRound);
                layer.setLineJoin(kCALineJoinRound);
            }
            self.layer().unwrap().addSublayer(&layer);
            layer
        });
        SHEET.with_borrow_mut(|s| {
            let Some(s) = s else { return };
            s.marks.push(layers);
            s.drawing = Some(mark);
        });
        self.go_on(p, false);
    }

    fn go_on(&self, p: Point, constrain: bool) {
        SHEET.with_borrow_mut(|s| {
            let Some(Sheet { drawing: Some(mark), marks, .. }) = s else { return };
            mark.drag(p, constrain);
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            let path = cg_path(&mark.path().0);
            for layer in &marks[marks.len() - 1] {
                layer.setPath(Some(&path));
            }
            CATransaction::commit();
        });
    }
}

/// The pointer let go of the mark.
fn finish() {
    let stray = SHEET.with_borrow_mut(|s| s.as_mut()?.drawing.take()).is_some_and(|m| !m.is_worth_keeping());
    if stray {
        undo();
    }
}

/// Takes the last mark away.
pub fn undo() {
    let last = SHEET.with_borrow_mut(|s| {
        let s = s.as_mut()?;
        s.drawing = None;
        s.marks.pop()
    });
    if let Some(mark) = last {
        for layer in mark {
            layer.removeFromSuperlayer();
        }
    }
}

pub fn active() -> bool {
    SHEET.with_borrow(Option::is_some)
}

pub fn tool() -> Tool {
    TOOL.get()
}

pub fn choose(tool: Tool) {
    TOOL.set(tool);
}

/// Lays the sheet over `screen`.
pub fn open(mtm: MainThreadMarker, screen: &sys::Screen) {
    close();
    let bounds = sys::to_ns(&screen.frame, mtm);
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        bounds,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    floating(&panel);
    // Below the menu bar, where a click on the clock stops the recording.
    panel.setLevel(NSMainMenuWindowLevel - 1);
    panel.setFrame_display(bounds, false);
    panel.setHasShadow(false);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    // Said out loud, or clicks would fall through where it is clear.
    panel.setIgnoresMouseEvents(false);
    let size = NSRect::new(NSPoint::ZERO, bounds.size);
    let paper: Retained<Paper> = unsafe { msg_send![super(Paper::alloc(mtm).set_ivars(())), initWithFrame: size] };
    paper.setWantsLayer(true);
    let options =
        NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
    let area = unsafe {
        NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), size, options, Some(&paper), None)
    };
    paper.addTrackingArea(&area);
    sys::cursor_in_background(true);
    panel.setContentView(Some(&paper));
    panel.orderFrontRegardless();
    hotkeys::set(Slot::Leave, Hotkey::parse("escape"));
    hotkeys::set(Slot::Undo, Hotkey::parse("cmd+z"));
    SHEET.set(Some(Sheet { panel, marks: Vec::new(), drawing: None }));
}

/// Takes the sheet away, and with it all that is drawn.
pub fn close() {
    if let Some(s) = SHEET.take() {
        hotkeys::set(Slot::Leave, None);
        hotkeys::set(Slot::Undo, None);
        s.panel.orderOut(None);
        NSCursor::arrowCursor().set();
        sys::cursor_in_background(false);
    }
}
