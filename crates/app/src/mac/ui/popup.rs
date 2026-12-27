//! A temporary, non-key panel. The front app keeps its paste shortcut.
//! It leaves after a few seconds, or as soon as the user turns to something else.
use super::{after, button, editor, floating, frame, label, overlay, symbol, sys};
use crate::mac::app;
use block2::RcBlock;
use jshot_core::hotkey::Hotkey;
use jshot_core::{Bitmap, Point, Rect, Size, layout};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Instant;
use sys::hotkeys::{self, Slot};

/// How long the popup stays, in milliseconds.
const STAYS: u64 = 3000;
/// How long it stays once a pointer that moved over it has come to rest.
const RESTS: u64 = 1500;

struct Popup {
    panel: Retained<Panel>,
    edit: Retained<NSButton>,
    clicks: [Option<Retained<AnyObject>>; 2],
    snip: Option<Arc<Bitmap>>,
    status: Retained<NSTextField>,
    key: Retained<NSTextField>,
    screen: u32,
    shown: Instant,
}

thread_local! {
    static OPEN: RefCell<Option<Popup>> = const { RefCell::new(None) };
}

pub fn visible() -> bool {
    OPEN.with_borrow(Option::is_some)
}

pub(super) fn screen(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    OPEN.with_borrow(|s| s.as_ref().and_then(|p| sys::ns_screen(p.screen, mtm)))
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotPopup"]
    struct Panel;
    unsafe impl NSObjectProtocol for Panel {}
    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_key(&self) -> bool { false }

        #[unsafe(method(edit:))]
        fn edit(&self, _: &AnyObject) {
            if let Some(b) = OPEN.with_borrow(|s| s.as_ref().and_then(|p| p.snip.clone())) {
                editor::open(self.mtm(), b);
                close(self.mtm());
            }
        }

        #[unsafe(method(otherApp:))]
        fn other_app(&self, _: &NSNotification) { close(self.mtm()) }
    }
);

/// Closes the popup on any click that is not on Edit. Watching the mouse needs
/// no permission, unlike watching the keyboard.
fn watch_clicks(shown: Instant) -> [Option<Retained<AnyObject>>; 2] {
    let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
    // Not from inside the handler, which closing removes.
    let leave = move || after(0, move |mtm| close_if(mtm, shown));
    let elsewhere = RcBlock::new(move |_: NonNull<NSEvent>| leave());
    let ours = RcBlock::new(move |e: NonNull<NSEvent>| {
        // Safety: AppKit passes a live event.
        if !on_edit(unsafe { e.as_ref() }) {
            leave();
        }
        e.as_ptr()
    });
    [
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &elsewhere),
        // Safety: the handler returns the event it was given.
        unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &ours) },
    ]
}

fn on_edit(e: &NSEvent) -> bool {
    OPEN.with_borrow(|s| {
        s.as_ref().is_some_and(|p| {
            let at = p.edit.convertPoint_fromView(e.locationInWindow(), None);
            e.windowNumber() == p.panel.windowNumber() && p.edit.mouse_inRect(at, p.edit.bounds())
        })
    })
}

fn surface(panel: &NSPanel) -> Retained<NSView> {
    let mtm = panel.mtm();
    let bounds = panel.contentView().unwrap().bounds();
    let content = NSView::initWithFrame(NSView::alloc(mtm), bounds);
    let ws = NSWorkspace::sharedWorkspace();
    let solid = ws.accessibilityDisplayShouldReduceTransparency() || ws.accessibilityDisplayShouldIncreaseContrast();
    if !solid && AnyClass::get(c"NSGlassEffectView").is_some() {
        let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), bounds);
        glass.setCornerRadius(22.0);
        glass.setContentView(Some(&content));
        panel.setContentView(Some(&glass));
    } else {
        let backdrop = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), bounds);
        backdrop.setMaterial(NSVisualEffectMaterial::Popover);
        backdrop.setState(NSVisualEffectState::Active);
        backdrop.setWantsLayer(true);
        let layer = backdrop.layer().unwrap();
        layer.setCornerRadius(22.0);
        layer.setMasksToBounds(true);
        if solid {
            layer.setBackgroundColor(Some(&NSColor::windowBackgroundColor().CGColor()));
            layer.setBorderColor(Some(&NSColor::labelColor().CGColor()));
            layer.setBorderWidth(1.0);
        }
        backdrop.addSubview(&content);
        panel.setContentView(Some(&backdrop));
    }
    content
}

pub fn show(mtm: MainThreadMarker, snip: Arc<Bitmap>, near: Rect) {
    close(mtm);
    let Some(screen) = sys::screens(mtm).into_iter().max_by(|a, b| {
        let overlap = |s: &sys::Screen| {
            let r = near.intersect(&s.frame);
            r.w * r.h
        };
        overlap(a).total_cmp(&overlap(b))
    }) else {
        return;
    };
    let visible = sys::ns_screen(screen.id, mtm).map_or(screen.frame, |s| sys::from_ns(s.visibleFrame(), mtm));
    let area = layout::popup(near, visible, Size { w: 206.0, h: 46.0 });
    let panel: Retained<Panel> = unsafe {
        msg_send![Panel::alloc(mtm),
        initWithContentRect: sys::to_ns(&area, mtm), styleMask: NSWindowStyleMask::NonactivatingPanel,
        backing: NSBackingStoreType::Buffered, defer: false]
    };
    floating(&panel);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    let content = surface(&panel);
    let tick = NSImageView::imageViewWithImage(&symbol("checkmark.circle.fill", "Copied"), mtm);
    tick.setContentTintColor(Some(&NSColor::systemGreenColor()));
    tick.setFrame(frame(14.0, 13.0, 19.0, 20.0));
    content.addSubview(&tick);
    let status = label(&content, "Copied", frame(38.0, 13.0, 50.0, 20.0));
    let key = label(&content, "⌘C", frame(90.0, 13.0, 32.0, 20.0));
    key.setTextColor(Some(&NSColor::secondaryLabelColor()));
    key.setAccessibilityLabel(Some(ns_string!("Command C to copy again")));
    let edit = button(&content, "Edit", frame(127.0, 7.0, 71.0, 32.0), &panel, sel!(edit:));
    panel.orderFrontRegardless();
    key.setHidden(!hotkeys::set(Slot::Copy, Hotkey::parse("cmd+c")));
    hotkeys::set(Slot::CopyAlt, Hotkey::parse("ctrl+c"));
    let shown = Instant::now();
    // Command-Tab and the Dock switch apps without a click the monitors see.
    unsafe {
        NSWorkspace::sharedWorkspace().notificationCenter().addObserver_selector_name_object(
            &panel,
            sel!(otherApp:),
            Some(NSWorkspaceDidActivateApplicationNotification),
            None,
        );
    }
    let clicks = watch_clicks(shown);
    OPEN.set(Some(Popup { panel, edit, clicks, snip: Some(snip), status, key, screen: screen.id, shown }));
    let pointer = sys::pointer(mtm);
    after(STAYS, move |mtm| expire(mtm, shown, pointer));
}

/// A pointer on its way to Edit keeps the popup open. One that only rests there
/// does not: the popup often appears right under it.
fn expire(mtm: MainThreadMarker, shown: Instant, before: Point) {
    if let Some(bounds) = OPEN.with_borrow(|s| s.as_ref().filter(|p| p.shown == shown).map(|p| p.panel.frame())) {
        let now = sys::pointer(mtm);
        if now != before && sys::from_ns(bounds, mtm).contains(now) {
            after(RESTS, move |mtm| expire(mtm, shown, now));
        } else {
            close(mtm);
        }
    }
}

/// Closes the popup, unless a newer one has taken its place.
fn close_if(mtm: MainThreadMarker, shown: Instant) {
    if OPEN.with_borrow(|s| s.as_ref().is_some_and(|p| p.shown == shown)) {
        close(mtm);
    }
}

pub fn copy(mtm: MainThreadMarker) {
    let Some((snip, shown)) = OPEN.with_borrow_mut(|s| {
        let p = s.as_mut()?;
        let snip = p.snip.take()?;
        p.key.setHidden(true);
        p.status.setFrame(frame(38.0, 13.0, 91.0, 20.0));
        p.status.setStringValue(ns_string!("Copied again"));
        Some((snip, p.shown))
    }) else {
        return;
    };
    clear_keys();
    app::copy(Arc::unwrap_or_clone(snip), move || {
        after(250, move |_| close_if(mtm, shown));
    });
}

fn clear_keys() {
    hotkeys::set(Slot::Copy, None);
    hotkeys::set(Slot::CopyAlt, None);
}

/// Also called before freezing a new snip. Remove even a still-fading confirmation.
pub fn close(_mtm: MainThreadMarker) {
    overlay::clear_confirmation();
    if let Some(p) = OPEN.take() {
        clear_keys();
        for monitor in p.clicks.iter().flatten() {
            // Safety: these came from `watch_clicks`.
            unsafe { NSEvent::removeMonitor(monitor) };
        }
        // Safety: the panel is an object like any other.
        unsafe { NSWorkspace::sharedWorkspace().notificationCenter().removeObserver(&p.panel) };
        p.panel.orderOut(None);
        sys::trim_memory();
        super::trim_when_idle();
    }
}
