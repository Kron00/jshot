//! A ring around every click while recording. It is the one window of ours that
//! is in the video, so that whoever watches sees what was pressed.
use super::{floating, frame, sys};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::*;
use std::cell::RefCell;
use std::ptr::NonNull;
use sys::render::cg_color;

const SIZE: f64 = 52.0;
/// Models look at about one picture a second, so a short flash would be lost on them.
const LASTS: f64 = 1.0;

struct Rings {
    panel: Retained<NSPanel>,
    ring: Retained<CALayer>,
    clicks: Option<Retained<AnyObject>>,
}

thread_local! {
    static RINGS: RefCell<Option<Rings>> = const { RefCell::new(None) };
}

/// Starts to mark clicks. Returns the number of the window to leave in the video.
pub fn start(mtm: MainThreadMarker) -> u32 {
    stop();
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame(0.0, 0.0, SIZE, SIZE),
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    floating(&panel);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(false);
    let view = panel.contentView().unwrap();
    view.setWantsLayer(true);
    let ring = CALayer::layer();
    ring.setFrame(frame(4.0, 4.0, SIZE - 8.0, SIZE - 8.0));
    ring.setCornerRadius(SIZE / 2.0 - 4.0);
    ring.setBorderWidth(3.0);
    let yellow = jshot_core::color::rgb(0xffcc00);
    ring.setBorderColor(Some(&cg_color(yellow)));
    ring.setBackgroundColor(Some(&cg_color(yellow.with_alpha(0.2))));
    // A dark edge, for clicks on something bright.
    ring.setShadowOpacity(0.6);
    ring.setShadowRadius(1.5);
    ring.setShadowOffset(NSSize::ZERO);
    ring.setOpacity(0.0);
    view.layer().unwrap().addSublayer(&ring);
    panel.setFrameOrigin(origin());
    panel.orderFrontRegardless();
    let clicked = RcBlock::new(|_: NonNull<NSEvent>| show());
    let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
    // Watching the mouse needs no permission, unlike watching the keyboard.
    let clicks = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &clicked);
    let window = panel.windowNumber() as u32;
    RINGS.set(Some(Rings { panel, ring, clicks }));
    window
}

fn origin() -> NSPoint {
    let p = NSEvent::mouseLocation();
    NSPoint { x: p.x - SIZE / 2.0, y: p.y - SIZE / 2.0 }
}

fn show() {
    RINGS.with_borrow(|r| {
        let Some(r) = r else { return };
        r.panel.setFrameOrigin(origin());
        let fade = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("opacity")));
        let steps = |v: [f64; 3]| NSArray::from_retained_slice(&v.map(NSNumber::new_f64));
        // Safety: numbers are what an opacity animation takes.
        unsafe { fade.setValues(Some(&Retained::cast_unchecked(steps([1.0, 1.0, 0.0])))) };
        fade.setKeyTimes(Some(&steps([0.0, 0.8, 1.0])));
        fade.setDuration(LASTS);
        r.ring.addAnimation_forKey(&fade, Some(ns_string!("click")));
    });
}

pub fn stop() {
    if let Some(r) = RINGS.take() {
        if let Some(clicks) = &r.clicks {
            // Safety: this came from `start`.
            unsafe { NSEvent::removeMonitor(clicks) };
        }
        r.panel.orderOut(None);
    }
}
