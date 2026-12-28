//! A temporary, non-key panel. The front app keeps its paste shortcut.
//! It leaves after a few seconds, or as soon as the user turns to something else.
use super::{after, button, editor, floating, frame, label, overlay, symbol, sys};
use crate::mac::app;
use block2::RcBlock;
use jshot_core::hotkey::Hotkey;
use jshot_core::recording::{clock, file_size};
use jshot_core::{Bitmap, Point, Rect, Size, layout};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Instant;
use sys::hotkeys::{self, Slot};
use sys::record::Video;

/// A panel owns its timers. Closing it early cancels pending work, including
/// when another panel immediately takes its place.
pub struct Timer(Retained<NSTimer>);

impl Timer {
    pub fn new(seconds: f64, repeats: bool, f: impl Fn(MainThreadMarker) + Send + 'static) -> Self {
        let block = RcBlock::new(move |_: NonNull<NSTimer>| f(MainThreadMarker::new().unwrap()));
        // Safety: the callback is Send and scheduled on the main run loop.
        Self(unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, repeats, &block) })
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

/// How long the popup stays, in seconds.
const STAYS: f64 = 3.0;
/// How long it stays once a pointer that moved over it has come to rest.
const RESTS: f64 = 1.5;

/// What the popup is about.
enum Copied {
    /// Gone once it was copied again.
    Snip(Option<Arc<Bitmap>>),
    Video(PathBuf),
}

struct Popup {
    panel: Retained<Panel>,
    /// Edit for a snip, Show for a video.
    action: Retained<NSButton>,
    clicks: [Option<Retained<AnyObject>>; 2],
    copied: Copied,
    status: Retained<NSTextField>,
    /// The shortcut of a snip, the length and size of a video.
    detail: Retained<NSTextField>,
    screen: u32,
    shown: Instant,
    timeout: Timer,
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

        #[unsafe(method(act:))]
        fn act(&self, _: &AnyObject) {
            let mtm = self.mtm();
            // Copied out first: opening the editor may look at the popup.
            let (snip, file) = OPEN.with_borrow(|s| match s.as_ref().map(|p| &p.copied) {
                Some(Copied::Snip(b)) => (b.clone(), None),
                Some(Copied::Video(f)) => (None, Some(f.clone())),
                None => (None, None),
            });
            match (snip, file) {
                (Some(b), _) => editor::open(mtm, b),
                (_, Some(f)) => sys::show_in_finder(&f),
                _ => return,
            }
            close(mtm);
        }

        #[unsafe(method(otherApp:))]
        fn other_app(&self, _: &NSNotification) { close(self.mtm()) }
    }
);

/// Closes the popup on any click that is not on its button. Watching the mouse needs
/// no permission, unlike watching the keyboard.
fn watch_clicks(shown: Instant) -> [Option<Retained<AnyObject>>; 2] {
    let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
    // Not from inside the handler, which closing removes.
    let leave = move || after(0, move |mtm| close_if(mtm, shown));
    let elsewhere = RcBlock::new(move |_: NonNull<NSEvent>| leave());
    let ours = RcBlock::new(move |e: NonNull<NSEvent>| {
        // Safety: AppKit passes a live event.
        if !on_button(unsafe { e.as_ref() }) {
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

fn on_button(e: &NSEvent) -> bool {
    OPEN.with_borrow(|s| {
        s.as_ref().is_some_and(|p| {
            let at = p.action.convertPoint_fromView(e.locationInWindow(), None);
            e.windowNumber() == p.panel.windowNumber() && p.action.mouse_inRect(at, p.action.bounds())
        })
    })
}

pub(super) fn surface(panel: &NSPanel) -> Retained<NSView> {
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

/// Offers to edit the snip that was just copied.
pub fn show(mtm: MainThreadMarker, snip: Arc<Bitmap>, near: Rect) {
    let text = ["Copied", "⌘C", "Edit"];
    let Some(detail) = open(mtm, near, Copied::Snip(Some(snip)), text, [50.0, 32.0, 71.0]) else { return };
    detail.setAccessibilityLabel(Some(ns_string!("Command C to copy again")));
    detail.setHidden(!hotkeys::set(Slot::Copy, Hotkey::parse("cmd+c")));
    hotkeys::set(Slot::CopyAlt, Hotkey::parse("ctrl+c"));
}

/// Says that the video is ready to paste, and offers to show its file.
pub fn show_video(mtm: MainThreadMarker, video: &Video, near: Rect) {
    let sound = if video.silent { " · no sound" } else { "" };
    let detail = format!("{} · {}{sound}", clock(video.seconds), file_size(video.bytes));
    let width = text_width(mtm, &detail) + 6.0;
    open(mtm, near, Copied::Video(video.file.clone()), ["Video copied", &detail, "Show"], [89.0, width, 71.0]);
}

/// Measure with the same font and insets as the panel's labels.
pub(super) fn text_width(mtm: MainThreadMarker, text: &str) -> f64 {
    NSTextField::labelWithString(&NSString::from_str(text), mtm).fittingSize().width.ceil()
}

/// Shows a popup with a tick, a status, a detail and a button. Returns the detail.
fn open(
    mtm: MainThreadMarker,
    near: Rect,
    copied: Copied,
    [status, detail, action]: [&str; 3],
    widths: [f64; 3],
) -> Option<Retained<NSTextField>> {
    // The flash that confirms this very snip goes on.
    close_panel();
    let screen = sys::screens(mtm).into_iter().max_by(|a, b| {
        let overlap = |s: &sys::Screen| {
            let r = near.intersect(&s.frame);
            r.w * r.h
        };
        overlap(a).total_cmp(&overlap(b))
    })?;
    let visible = sys::ns_screen(screen.id, mtm).map_or(screen.frame, |s| sys::from_ns(s.visibleFrame(), mtm));
    let detail_x = 38.0 + widths[0] + 2.0;
    let action_x = detail_x + widths[1] + 5.0;
    let area = layout::popup(near, visible, Size { w: action_x + widths[2] + 8.0, h: 46.0 });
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
    let status = label(&content, status, frame(38.0, 13.0, widths[0], 20.0));
    let detail = label(&content, detail, frame(detail_x, 13.0, widths[1], 20.0));
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let action = button(&content, action, frame(action_x, 7.0, widths[2], 32.0), &panel, sel!(act:));
    if matches!(copied, Copied::Video(_)) {
        action.setAccessibilityLabel(Some(ns_string!("Show recording in Finder")));
        action.setToolTip(Some(ns_string!("Show in Finder")));
    }
    panel.orderFrontRegardless();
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
    let pointer = sys::pointer(mtm);
    let timeout = Timer::new(STAYS, false, move |mtm| expire(mtm, pointer));
    OPEN.set(Some(Popup {
        panel,
        action,
        clicks,
        copied,
        status,
        detail: detail.clone(),
        screen: screen.id,
        shown,
        timeout,
    }));
    Some(detail)
}

/// A pointer on its way to the button keeps the popup open. One that only rests there
/// does not: the popup often appears right under it.
fn expire(mtm: MainThreadMarker, before: Point) {
    let now = sys::pointer(mtm);
    let extend = OPEN.with_borrow_mut(|s| {
        let Some(p) = s else { return false };
        if now == before || !sys::from_ns(p.panel.frame(), mtm).contains(now) {
            return false;
        }
        p.timeout = Timer::new(RESTS, false, move |mtm| expire(mtm, now));
        true
    });
    if !extend {
        close(mtm);
    }
}

/// Closes the popup, unless a newer one has taken its place.
fn close_if(mtm: MainThreadMarker, shown: Instant) {
    if OPEN.with_borrow(|s| s.as_ref().is_some_and(|p| p.shown == shown)) {
        close(mtm);
    }
}

pub fn copy(_mtm: MainThreadMarker) {
    let Some((snip, shown)) = OPEN.with_borrow_mut(|s| {
        let p = s.as_mut()?;
        let Copied::Snip(snip) = &mut p.copied else { return None };
        let snip = snip.take()?;
        p.detail.setHidden(true);
        p.status.setFrame(frame(38.0, 13.0, 91.0, 20.0));
        p.status.setStringValue(ns_string!("Copied again"));
        Some((snip, p.shown))
    }) else {
        return;
    };
    clear_keys();
    app::copy(Arc::unwrap_or_clone(snip), move || {
        OPEN.with_borrow_mut(|s| {
            if let Some(p) = s.as_mut().filter(|p| p.shown == shown) {
                p.timeout = Timer::new(0.25, false, close);
            }
        });
    });
}

fn clear_keys() {
    hotkeys::set(Slot::Copy, None);
    hotkeys::set(Slot::CopyAlt, None);
}

/// Also called before freezing a new snip. Remove even a still-fading confirmation.
pub fn close(_mtm: MainThreadMarker) {
    overlay::clear_confirmation();
    close_panel();
}

fn close_panel() {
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
