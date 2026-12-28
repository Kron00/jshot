//! A layer-hosting panel per display. Only the four dim strips, outline and
//! ruler change during a drag. The captured image stays on its original layer.
use super::{after, floating, frame, sys};
use jshot_core::geometry::rect;
use jshot_core::layout::dimension_label;
use jshot_core::selection::{Modifiers, Picker, Target};
use jshot_core::{Color, Rect, Size};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::*;
use std::cell::RefCell;
use sys::capture::{Frame, Frozen};
use sys::render::cg_color;

struct Session {
    frozen: Frozen,
    picker: Picker,
    displays: Vec<Display>,
    done: Box<dyn FnOnce(Frozen, Option<Target>)>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Session>> = const { RefCell::new(None) };
    static FLASH: RefCell<Vec<Retained<NSPanel>>> = const { RefCell::new(Vec::new()) };
}

pub fn visible() -> bool {
    ACTIVE.with_borrow(Option::is_some)
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotPicker"]
    struct Panel;
    unsafe impl NSObjectProtocol for Panel {}
    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_key(&self) -> bool { true }

        #[unsafe(method(sendEvent:))]
        fn send(&self, event: &NSEvent) {
            if !handle(event, self.mtm()) {
                unsafe { let _: () = msg_send![super(self), sendEvent: event]; }
            }
        }
    }
);

/// A white line around a dark one. White alone is lost on a light window, and
/// dark alone on a dark one.
struct Outline {
    white: Retained<CALayer>,
    dark: Retained<CALayer>,
}

impl Outline {
    fn new(parent: &CALayer) -> Self {
        let line = |color: Color| {
            let layer = CALayer::layer();
            layer.setBorderColor(Some(&cg_color(color)));
            layer
        };
        let (white, dark) = (line(Color::WHITE), line(Color::BLACK.with_alpha(0.7)));
        white.addSublayer(&dark);
        parent.addSublayer(&white);
        Self { white, dark }
    }

    /// `r` is where the white line goes, in the coordinates of the parent.
    fn place(&self, r: NSRect, w: f64) {
        self.white.setBorderWidth(w);
        self.dark.setBorderWidth(w);
        self.white.setFrame(r);
        self.dark.setFrame(frame(w, w, (r.size.width - 2.0 * w).max(0.0), (r.size.height - 2.0 * w).max(0.0)));
    }
}

struct Display {
    panel: Retained<Panel>,
    screen: sys::Screen,
    base: Retained<CALayer>,
    shade: [Retained<CALayer>; 4],
    outline: Outline,
    contrast: bool,
    tag: Retained<CALayer>,
    text: Retained<CATextLayer>,
}

impl Display {
    fn new(mtm: MainThreadMarker, f: &Frame) -> Self {
        let screen = f.screen;
        let bounds = sys::to_ns(&screen.frame, mtm);
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel: Retained<Panel> = unsafe {
            msg_send![Panel::alloc(mtm),
            initWithContentRect: bounds, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
        };
        floating(&panel);
        panel.setFrame_display(bounds, false);
        panel.setHasShadow(false);
        panel.setAcceptsMouseMovedEvents(true);
        panel.disableCursorRects();
        panel.setTitle(ns_string!("Select a screenshot area"));
        let view = panel.contentView().unwrap();
        let base = CALayer::layer();
        base.setFrame(view.bounds());
        base.setContentsScale(screen.scale);
        // CALayer accepts a CGImageRef as its contents and retains it.
        let image = std::ptr::from_ref(&*f.image).cast::<AnyObject>();
        unsafe { base.setContents(image.as_ref()) };
        view.setLayer(Some(&base));
        view.setWantsLayer(true);

        let workspace = NSWorkspace::sharedWorkspace();
        let contrast = workspace.accessibilityDisplayShouldIncreaseContrast();
        let dim = cg_color(Color::BLACK.with_alpha(if contrast { 0.42 } else { 0.3 }));
        let shade = std::array::from_fn(|_| {
            let layer = CALayer::layer();
            layer.setBackgroundColor(Some(&dim));
            base.addSublayer(&layer);
            layer
        });
        let outline = Outline::new(&base);
        let tag = CALayer::layer();
        tag.setCornerRadius(7.0);
        let solid = workspace.accessibilityDisplayShouldReduceTransparency() || contrast;
        tag.setBackgroundColor(Some(&cg_color(Color::BLACK.with_alpha(if solid { 1.0 } else { 0.82 }))));
        let text = CATextLayer::layer();
        text.setContentsScale(screen.scale);
        text.setAlignmentMode(unsafe { kCAAlignmentCenter });
        text.setFontSize(12.0);
        text.setForegroundColor(Some(&cg_color(Color::WHITE)));
        tag.addSublayer(&text);
        base.addSublayer(&tag);
        Self { panel, screen, base, shade, outline, contrast, tag, text }
    }

    fn local(&self, r: Rect) -> NSRect {
        let s = self.screen.frame;
        frame(r.x - s.x, s.bottom() - r.bottom(), r.w, r.h)
    }

    fn place(&self, layer: &CALayer, r: Rect) {
        layer.setFrame(self.local(r));
    }

    fn update(&self, picker: &Picker) {
        let s = self.screen.frame;
        let selection = picker.area().or_else(|| picker.hovered().map(|w| w.frame));
        let r = selection.map(|r| r.intersect(&s)).filter(|r| !r.is_empty());
        self.tag.setHidden(true);
        self.outline.white.setHidden(r.is_none());
        let Some(r) = r else {
            self.place(&self.shade[0], s);
            for layer in &self.shade[1..] {
                layer.setHidden(true);
            }
            return;
        };
        for layer in &self.shade[1..] {
            layer.setHidden(false);
        }
        self.place(&self.shade[0], rect(s.x, s.y, s.w, r.y - s.y));
        self.place(&self.shade[1], rect(s.x, r.bottom(), s.w, s.bottom() - r.bottom()));
        self.place(&self.shade[2], rect(s.x, r.y, r.x - s.x, r.h));
        self.place(&self.shade[3], rect(r.right(), r.y, s.right() - r.right(), r.h));
        // Bold around a window. Thin around an area, whose edges the user has to see.
        let width = if self.contrast || picker.area().is_none() { 2.0 } else { 1.0 };
        // The white line goes around the selection, but never off the screen.
        self.outline.place(self.local(r.inset(-width).intersect(&s)), width);
        if picker.area().is_some() {
            let px = r.translate(-s.x, -s.y).scaled(self.screen.scale).rounded();
            let text = format!("{:.0} × {:.0}", px.w, px.h);
            let size = Size { w: 22.0 + 7.0 * text.chars().count() as f64, h: 24.0 };
            let p = picker.pointer();
            let corner = jshot_core::geometry::pt(p.x.clamp(r.x, r.right()), p.y.clamp(r.y, r.bottom()));
            self.place(&self.tag, dimension_label(corner, s, size));
            self.text.setFrame(frame(0.0, 3.0, size.w, 17.0));
            unsafe { self.text.setString(Some(&NSString::from_str(&text))) };
            self.text.displayIfNeeded();
            self.tag.setHidden(false);
        }
    }
}

fn without_animation(f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    f();
    CATransaction::commit();
}

pub fn show(mtm: MainThreadMarker, frozen: Frozen, done: impl FnOnce(Frozen, Option<Target>) + 'static) {
    let screens = frozen.frames.iter().map(|f| f.screen.frame).collect();
    let picker = Picker::new(screens, frozen.windows.clone(), sys::pointer(mtm));
    let mut displays = Vec::new();
    without_animation(|| {
        for f in &frozen.frames {
            let display = Display::new(mtm, f);
            display.update(&picker);
            display.panel.orderFrontRegardless();
            displays.push(display);
        }
    });
    let key = displays[picker.screen_at(picker.pointer())].panel.clone();
    ACTIVE.set(Some(Session { frozen, picker, displays, done: Box::new(done) }));
    key.makeKeyWindow();
    NSCursor::crosshairCursor().push();
    CATransaction::flush();
}

/// Closes the overlay as if the user had pressed Escape.
pub fn cancel(mtm: MainThreadMarker) {
    end(mtm, None);
}

fn end(mtm: MainThreadMarker, target: Option<Target>) {
    let Some(Session { frozen, displays, done, .. }) = ACTIVE.take() else { return };
    NSCursor::crosshairCursor().pop();
    without_animation(|| {
        for d in displays {
            d.panel.orderOut(None);
            unsafe { d.base.setContents(None) };
        }
    });
    let area = match target {
        Some(Target::Screen(i)) => Some(frozen.frames[i].screen.frame),
        Some(Target::Area(r)) => Some(r),
        Some(Target::Window(id)) => frozen.windows.iter().find(|w| w.id == id).map(|w| w.frame),
        None => None,
    };
    done(frozen, target);
    if let Some(r) = area {
        confirm(mtm, r);
    }
}

fn handle(e: &NSEvent, mtm: MainThreadMarker) -> bool {
    let mut finish = None;
    let handled = ACTIVE.with_borrow_mut(|session| {
        let Some(s) = session else { return false };
        let picker = &mut s.picker;
        let flags = e.modifierFlags();
        let modifiers = Modifiers {
            shift: flags.contains(NSEventModifierFlags::Shift),
            option: flags.contains(NSEventModifierFlags::Option),
        };
        let point = || {
            e.window(mtm).map_or_else(
                || sys::pointer(mtm),
                |w| sys::point_from_ns(w.convertPointToScreen(e.locationInWindow()), mtm),
            )
        };
        match e.r#type() {
            NSEventType::RightMouseDown => finish = Some(None),
            NSEventType::LeftMouseDown => picker.press(point()),
            NSEventType::MouseMoved | NSEventType::LeftMouseDragged => {
                NSCursor::crosshairCursor().set();
                picker.moved(point(), modifiers);
            }
            NSEventType::FlagsChanged => picker.moved(picker.pointer(), modifiers),
            NSEventType::LeftMouseUp => {
                let p = point();
                picker.moved(p, modifiers);
                finish = picker.release(p).map(Some);
            }
            NSEventType::KeyDown => match e.keyCode() {
                53 => finish = Some(None),
                36 | 76 => finish = Some(Some(picker.screen())),
                49 => picker.set_moving(true),
                _ => {}
            },
            NSEventType::KeyUp if e.keyCode() == 49 => picker.set_moving(false),
            _ => return false,
        }
        if finish.is_none() {
            without_animation(|| {
                for d in &s.displays {
                    d.update(picker);
                }
            });
        }
        true
    });
    if let Some(target) = finish {
        end(mtm, target);
    }
    handled
}

pub fn clear_confirmation() {
    let panels = FLASH.take();
    if !panels.is_empty() {
        for panel in panels {
            panel.orderOut(None);
        }
        CATransaction::flush();
    }
}

fn confirm(mtm: MainThreadMarker, area: Rect) {
    let reduced = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    for screen in sys::screens(mtm) {
        let r = area.intersect(&screen.frame);
        if r.is_empty() {
            continue;
        }
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            sys::to_ns(&r, mtm),
            NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        floating(&panel);
        panel.setHasShadow(false);
        panel.setIgnoresMouseEvents(true);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        let view = panel.contentView().unwrap();
        view.setWantsLayer(true);
        let layer = view.layer().unwrap();
        Outline::new(&layer).place(view.bounds(), 2.0);
        layer.setBackgroundColor(Some(&cg_color(Color::WHITE.with_alpha(0.09))));
        panel.orderFrontRegardless();
        if !reduced {
            let fade = CABasicAnimation::animationWithKeyPath(Some(ns_string!("opacity")));
            unsafe {
                fade.setFromValue(Some(&NSNumber::new_f32(1.0)));
                fade.setToValue(Some(&NSNumber::new_f32(0.0)));
            }
            fade.setDuration(0.15);
            layer.setOpacity(0.0);
            layer.addAnimation_forKey(&fade, None);
        }
        FLASH.with_borrow_mut(|v| v.push(panel));
    }
    // An earlier timeout must not cut a second confirmation short.
    let first = FLASH.with_borrow(|v| v.first().map(|p| p.windowNumber()));
    after(150, move |_| {
        if FLASH.with_borrow(|v| v.first().map(|p| p.windowNumber())) == first {
            clear_confirmation();
        }
        super::trim_when_idle();
    });
}
