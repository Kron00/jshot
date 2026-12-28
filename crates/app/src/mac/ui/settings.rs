//! Settings doubles as the first-run window.
use super::popup::Timer;
use super::{alert, button, frame, front, label, menu, sys, window};
use crate::mac::{app, updates};
use jshot_core::hotkey::Hotkey;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use sys::permissions;

struct Access {
    title: Retained<NSTextField>,
    note: Retained<NSTextField>,
    button: Retained<NSButton>,
    poll: Option<Timer>,
}

struct Settings {
    window: Retained<NSWindow>,
    shortcut: Retained<NSButton>,
    hint: Retained<NSTextField>,
    status: Retained<NSTextField>,
    check: Retained<NSButton>,
    login: Retained<NSSwitch>,
    fade: Retained<NSSwitch>,
    hidden: Retained<NSTextField>,
    permission: Option<Access>,
}

thread_local! {
    static OPEN: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static NEEDS_RESTART: Cell<bool> = const { Cell::new(false) };
}

pub fn visible() -> bool {
    OPEN.with_borrow(Option::is_some)
}

const HINT: &str = "Press twice to record or stop.";

fn recording(on: bool, error: Option<&str>) {
    if RECORDING.replace(on) != on {
        app::pause_hotkey(on);
    }
    OPEN.with_borrow(|current| {
        if let Some(s) = current {
            let title = if on { "Press keys…".into() } else { app::settings().hotkey.to_string() };
            s.shortcut.setTitle(&NSString::from_str(&title));
            s.shortcut.setAccessibilityLabel(Some(&NSString::from_str(&format!("Screenshot shortcut, {title}"))));
            let hint = if on { "Press Esc to cancel." } else { HINT };
            s.hint.setStringValue(&NSString::from_str(error.unwrap_or(hint)));
            let color = if error.is_some() { NSColor::systemRedColor() } else { NSColor::secondaryLabelColor() };
            s.hint.setTextColor(Some(&color));
        }
    });
}

fn record(e: &NSEvent) {
    if e.keyCode() == 53 {
        return recording(false, None);
    }
    let flags = e.modifierFlags();
    let key = Hotkey {
        code: e.keyCode(),
        command: flags.contains(NSEventModifierFlags::Command),
        shift: flags.contains(NSEventModifierFlags::Shift),
        option: flags.contains(NSEventModifierFlags::Option),
        control: flags.contains(NSEventModifierFlags::Control),
    };
    let error = if key.caps().last() == Some(&"?") {
        Some("Choose a different key.")
    } else if !key.is_safe() {
        Some("Use ⌘, ⌥, ⌃, or a function key.")
    } else if !app::set_hotkey(key) {
        Some("Shortcut in use. Try another.")
    } else {
        menu::refresh();
        None
    };
    recording(false, error);
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotSettings"]
    struct Controller;
    unsafe impl NSObjectProtocol for Controller {}
    unsafe impl NSWindowDelegate for Controller {
        #[unsafe(method(windowWillClose:))]
        fn closing(&self, _: &NSNotification) {
            recording(false, None);
            let old = OPEN.take();
            sys::on_main(move |_| drop(old));
            sys::trim_memory();
            super::trim_when_idle();
        }
        #[unsafe(method(windowDidResignKey:))]
        fn resign(&self, _: &NSNotification) { recording(false, None); }
        #[unsafe(method(windowDidBecomeKey:))]
        fn active(&self, _: &NSNotification) { refresh(self.mtm()); }
    }
    impl Controller {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts(&self) -> bool { true }
        #[unsafe(method(performKeyEquivalent:))]
        fn equivalent(&self, e: &NSEvent) -> bool {
            if RECORDING.get() && e.r#type() == NSEventType::KeyDown {
                record(e);
                true
            } else {
                unsafe { msg_send![super(self), performKeyEquivalent: e] }
            }
        }
        #[unsafe(method(keyDown:))]
        fn key(&self, e: &NSEvent) {
            if RECORDING.get() { record(e); }
            else if e.keyCode() == 53 { self.window().unwrap().close(); }
            else { unsafe { let _: () = msg_send![super(self), keyDown: e]; } }
        }
        #[unsafe(method(record:))]
        fn shortcut(&self, _: &AnyObject) {
            self.window().unwrap().makeFirstResponder(Some(self));
            recording(!RECORDING.get(), None);
        }
        #[unsafe(method(toggle:))]
        fn toggle(&self, sender: &NSSwitch) {
            recording(false, None);
            let on = sender.state() == NSControlStateValueOn;
            match sender.tag() {
                1 => {
                    if let Err(e) = permissions::set_opens_at_login(on) {
                        alert(self.mtm(), "Couldn’t change Open at login", &e);
                    }
                    refresh(self.mtm());
                }
                2 => app::set_auto_update(on),
                4 => {
                    app::set_voice(on);
                    if on && permissions::microphone_blocked() {
                        permissions::open_microphone_settings();
                    }
                }
                5 => app::set_fade_bar(on),
                6 => app::set_trash_videos(on),
                7 => {
                    app::set_draw(on);
                    refresh(self.mtm());
                }
                _ => {
                    app::set_menu_bar(on);
                    refresh(self.mtm());
                }
            }
        }
        #[unsafe(method(check:))]
        fn check(&self, _: &AnyObject) {
            recording(false, None);
            updates::by_hand(self.mtm());
            refresh(self.mtm());
        }
        #[unsafe(method(access:))]
        fn access(&self, _: &AnyObject) {
            recording(false, None);
            if permissions::can_capture() || NEEDS_RESTART.get() {
                updates::restart(self.mtm());
            } else {
                permissions::request_capture();
                NEEDS_RESTART.set(true);
                refresh(self.mtm());
            }
        }
    }
);

/// The top left corner of the window, if it is open.
pub fn place() -> Option<(f64, f64)> {
    let f = OPEN.with_borrow(|s| s.as_ref().map(|s| s.window.frame()))?;
    Some((f.origin.x, f.origin.y + f.size.height))
}

pub fn show(mtm: MainThreadMarker) {
    show_at(mtm, None);
}

/// Shows the window with its top left corner at `place`, or in the middle.
pub fn show_at(mtm: MainThreadMarker, place: Option<(f64, f64)>) {
    if let Some(w) = OPEN.with_borrow(|s| s.as_ref().map(|s| s.window.clone())) {
        return front(&w);
    }
    let missing = !permissions::can_capture() || NEEDS_RESTART.get();
    let height = if missing { 502.0 } else { 410.0 };
    let w = window(mtm, "jshot", NSSize { width: 392.0, height }, NSWindowStyleMask::empty());
    let c: Retained<Controller> =
        unsafe { msg_send![Controller::alloc(mtm), initWithFrame: frame(0.0, 0.0, 392.0, height)] };
    w.setContentView(Some(&c));
    w.setDelegate(Some(ProtocolObject::from_ref(&*c)));
    let divider = |y| {
        let line = NSBox::initWithFrame(NSBox::alloc(mtm), frame(22.0, y, 348.0, 1.0));
        line.setBoxType(NSBoxType::Separator);
        c.addSubview(&line);
    };
    let permission = missing.then(|| {
        let title = label(&c, "Allow Screen Recording", frame(22.0, 467.0, 220.0, 20.0));
        title.setFont(Some(&NSFont::boldSystemFontOfSize(14.0)));
        let note = label(&c, "Turn on jshot in System Settings, then relaunch.", frame(22.0, 432.0, 348.0, 20.0));
        note.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        divider(413.0);
        let button = button(&c, "Allow…", frame(246.0, 461.0, 128.0, 32.0), &c, sel!(access:));
        let poll = Timer::new(1.2, true, |mtm| {
            if permissions::can_capture() {
                refresh(mtm);
            }
        });
        Access { title, note, button, poll: Some(poll) }
    });
    let title = label(&c, "Screenshot shortcut", frame(22.0, 370.0, 200.0, 20.0));
    title.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
    let hint = label(&c, HINT, frame(22.0, 350.0, 222.0, 18.0));
    hint.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    let shortcut = button(&c, "", frame(250.0, 355.0, 124.0, 34.0), &c, sel!(record:));
    shortcut.setAccessibilityHelp(Some(ns_string!(
        "Press once for a screenshot. Press twice to start or stop recording. While recording, press once to pause or continue."
    )));
    divider(333.0);
    let switch = |tag, name, on, y| {
        label(&c, name, frame(22.0, y, 280.0, 20.0));
        let control = NSSwitch::initWithFrame(NSSwitch::alloc(mtm), frame(328.0, y - 2.0, 42.0, 25.0));
        control.setAccessibilityLabel(Some(&NSString::from_str(name)));
        control.setTag(tag);
        control.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        unsafe {
            control.setTarget(Some(&c));
            control.setAction(Some(sel!(toggle:)));
        }
        c.addSubview(&control);
        control
    };
    let settings = app::settings();
    switch(4, "Record microphone", settings.voice, 299.0);
    switch(7, "Show draw button in recording bar", settings.draw, 261.0);
    let fade = switch(5, "Fade out recording bar", settings.fade_bar, 223.0);
    switch(6, "Move recordings to Trash after 7 days", settings.trash_videos, 185.0);
    switch(3, "Show in menu bar", settings.menu_bar, 147.0);
    let hidden = label(&c, "Reopen jshot for Settings", frame(140.0, 149.0, 180.0, 15.0));
    hidden.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    hidden.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let login = switch(1, "Open at login", permissions::opens_at_login(), 109.0);
    switch(2, "Update automatically", settings.auto_update, 71.0);
    divider(54.0);
    let status = label(&c, "", frame(22.0, 17.0, 232.0, 18.0));
    status.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    status.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let check = button(&c, "Check Now", frame(263.0, 11.0, 111.0, 31.0), &c, sel!(check:));
    OPEN.set(Some(Settings { window: w.clone(), shortcut, hint, status, check, login, fade, hidden, permission }));
    recording(false, None);
    refresh(mtm);
    w.center();
    if let Some((x, y)) = place {
        w.setFrameTopLeftPoint(NSPoint { x, y });
        // That display may be gone by now.
        if w.screen().is_none() {
            w.center();
        }
    }
    front(&w);
}

pub fn refresh(_mtm: MainThreadMarker) {
    use updates::Status;
    OPEN.with_borrow_mut(|open| {
        let Some(s) = open else { return };
        if let Some(access) = &mut s.permission {
            if permissions::can_capture() {
                access.poll = None;
                NEEDS_RESTART.set(true);
                access.title.setStringValue(ns_string!("Screen Recording allowed"));
                access.note.setStringValue(ns_string!("Relaunch jshot to get started."));
            }
            if NEEDS_RESTART.get() {
                access.button.setTitle(ns_string!("Relaunch"));
                access.button.setAccessibilityLabel(Some(ns_string!("Relaunch jshot")));
            }
        }
        s.login.setState(if permissions::opens_at_login() { NSControlStateValueOn } else { NSControlStateValueOff });
        s.hidden.setHidden(app::settings().menu_bar);
        // The button to draw is in the bar, so then it stays.
        s.fade.setEnabled(!app::settings().draw);
        let state = updates::status();
        s.status.setToolTip(None);
        let color = if state == Status::Updated { NSColor::labelColor() } else { NSColor::secondaryLabelColor() };
        s.status.setTextColor(Some(&color));
        s.check.setEnabled(state != Status::Checking);
        let action = if matches!(state, Status::Ready(_)) { ns_string!("Restart") } else { ns_string!("Check Now") };
        s.check.setTitle(action);
        s.check.setAccessibilityLabel(Some(action));
        let message = match state {
            Status::Unknown => String::new(),
            Status::Checking => "Checking…".into(),
            Status::UpToDate => "Up to date".into(),
            Status::Updated => "Just updated".into(),
            Status::Ready(v) => format!("{v} ready"),
            Status::Failed(reason) => {
                s.status.setToolTip(Some(&NSString::from_str(&reason)));
                "Check failed".into()
            }
        };
        let mut version = format!("Version {}", env!("CARGO_PKG_VERSION"));
        if !message.is_empty() {
            version.push_str(&format!("  ·  {message}"));
        }
        s.status.setStringValue(&NSString::from_str(&version));
    });
}
