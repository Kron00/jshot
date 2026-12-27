//! What shows during a recording: a pill that says it began, then only the
//! counter in the menu bar. None of it is in the video.
use super::{after, floating, frame, label, menu, popup, symbol, sys};
use crate::mac::{app, record};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::CATransaction;
use std::cell::RefCell;
use sys::permissions::Microphone;

/// How long the pill stays once the recording runs, in milliseconds.
const STAYS: u64 = 2000;

struct Pill {
    panel: Retained<NSPanel>,
    dot: Retained<NSImageView>,
    status: Retained<NSTextField>,
    detail: Retained<NSTextField>,
}

thread_local! {
    static PILL: RefCell<Option<Pill>> = const { RefCell::new(None) };
}

/// Shows at once that the shortcut worked. The recording begins a moment later.
pub fn starting(mtm: MainThreadMarker, screen: &sys::Screen) {
    clear(mtm);
    let visible = sys::ns_screen(screen.id, mtm).map_or(screen.frame, |s| sys::from_ns(s.visibleFrame(), mtm));
    let (w, h) = (236.0, 46.0);
    let area = jshot_core::geometry::rect(visible.x + (visible.w - w) / 2.0, visible.y + 12.0, w, h).rounded();
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        sys::to_ns(&area, mtm),
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    floating(&panel);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    let content = popup::surface(&panel);
    let dot = NSImageView::imageViewWithImage(&symbol("record.circle", "Recording"), mtm);
    dot.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    dot.setFrame(frame(14.0, 13.0, 19.0, 20.0));
    content.addSubview(&dot);
    let status = label(&content, "Starting…", frame(38.0, 13.0, 72.0, 20.0));
    let detail = label(&content, "", frame(110.0, 13.0, 112.0, 20.0));
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    detail.setAlignment(NSTextAlignment::Right);
    panel.orderFrontRegardless();
    CATransaction::flush();
    PILL.set(Some(Pill { panel, dot, status, detail }));
}

/// The first frame is in. `None`: the user wants no voice.
pub fn started(_mtm: MainThreadMarker, microphone: Option<Microphone>) {
    let window = PILL.with_borrow(|p| {
        let p = p.as_ref()?;
        p.dot.setImage(Some(&symbol("record.circle.fill", "Recording")));
        p.dot.setContentTintColor(Some(&NSColor::systemRedColor()));
        p.status.setStringValue(ns_string!("Recording"));
        let detail = match microphone {
            Some(Microphone::Blocked) => "Microphone is off".into(),
            Some(Microphone::Missing) => "No microphone".into(),
            _ => format!("{} to stop", app::settings().hotkey),
        };
        p.detail.setStringValue(&NSString::from_str(&detail));
        Some(p.panel.windowNumber())
    });
    tick();
    if let Some(window) = window {
        after(STAYS, move |mtm| fade(mtm, window));
    }
}

/// Counts in the menu bar for as long as the recording runs.
fn tick() {
    menu::refresh();
    if let Some(s) = record::elapsed() {
        // On the second, so that the counter never skips one.
        after(1000 - (s.fract() * 1000.0) as u64, |_| tick());
    }
}

fn fade(mtm: MainThreadMarker, window: isize) {
    if PILL.with_borrow(|p| p.as_ref().is_some_and(|p| p.panel.windowNumber() == window)) {
        PILL.with_borrow(|p| p.as_ref().unwrap().panel.animator().setAlphaValue(0.0));
        after(300, move |_| {
            if PILL.with_borrow(|p| p.as_ref().is_some_and(|p| p.panel.windowNumber() == window)) {
                clear(mtm);
            }
        });
    }
}

pub fn stopping(mtm: MainThreadMarker) {
    clear(mtm);
}

pub fn clear(_mtm: MainThreadMarker) {
    if let Some(p) = PILL.take() {
        p.panel.orderOut(None);
    }
    menu::refresh();
}
