//! Everything on screen. `app` decides when each part shows.

pub mod editor;
pub mod menu;
pub mod overlay;
pub mod popup;
pub mod recorder;
pub mod settings;
pub mod sketch;

use super::sys;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSRect, NSSize, NSString};
use std::time::Duration;

/// A plain error message. For the rare failure that needs words.
pub fn alert(mtm: MainThreadMarker, title: &str, text: &str) {
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(title));
    a.setInformativeText(&NSString::from_str(text));
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    a.runModal();
}

/// Offers one thing to do. Returns whether the user wants it.
pub fn ask(mtm: MainThreadMarker, title: &str, text: &str, action: &str) -> bool {
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(title));
    a.setInformativeText(&NSString::from_str(text));
    a.addButtonWithTitle(&NSString::from_str(action));
    a.addButtonWithTitle(&NSString::from_str("Not Now"));
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    a.runModal() == NSAlertFirstButtonReturn
}

/// Whether nothing of ours is open, so that an update may restart jshot.
pub fn is_idle() -> bool {
    !overlay::visible() && !popup::visible() && !editor::visible() && !settings::visible()
}

fn after(ms: u64, f: impl FnOnce(MainThreadMarker) + 'static) {
    let callback = sys::Handoff::new(f);
    let when = DispatchTime::try_from(Duration::from_millis(ms)).unwrap();
    DispatchQueue::main().after(when, move || callback.take()(MainThreadMarker::new().unwrap())).unwrap();
}

// Wait for AppKit to drain the event pool and release its backing stores.
fn trim_when_idle() {
    after(800, |_| {
        if is_idle() {
            sys::trim_memory();
        }
    });
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    sys::cg_rect(&jshot_core::geometry::rect(x, y, w, h))
}

fn symbol(name: &str, label: &str) -> Retained<NSImage> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(label)),
    )
    .expect("system symbol");
    image.setTemplate(true);
    image
}

fn button(view: &NSView, title: &str, at: NSRect, target: &AnyObject, action: Sel) -> Retained<NSButton> {
    let title = NSString::from_str(title);
    let b = unsafe { NSButton::buttonWithTitle_target_action(&title, Some(target), Some(action), view.mtm()) };
    b.setFrame(at);
    b.setAccessibilityLabel(Some(&title));
    view.addSubview(&b);
    b
}

fn label(view: &NSView, title: &str, at: NSRect) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(title), view.mtm());
    field.setFrame(at);
    view.addSubview(&field);
    field
}

fn floating(panel: &NSPanel) {
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
    panel.setHidesOnDeactivate(false);
    panel.setLevel(NSPopUpMenuWindowLevel + 1);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
}

fn window(mtm: MainThreadMarker, title: &str, size: NSSize, extra: NSWindowStyleMask) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | extra;
    let w = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame(0.0, 0.0, size.width, size.height),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { w.setReleasedWhenClosed(false) };
    w.setTitle(&NSString::from_str(title));
    w
}

fn front(w: &NSWindow) {
    w.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    NSApplication::sharedApplication(w.mtm()).activateIgnoringOtherApps(true);
}
