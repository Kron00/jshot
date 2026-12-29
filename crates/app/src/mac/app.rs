//! The flow: hotkey, freeze, pick, copy. Everything on screen lives in `ui`.

use super::sys::capture::{self, Frozen};
use super::sys::{self, hotkeys, in_background, pasteboard, permissions};
use super::{install, record, ui, updates};
use jshot_core::hotkey::Hotkey;
use jshot_core::recording::{Now, Press, Presses};
use jshot_core::selection::Target;
use jshot_core::settings::Settings;
use jshot_core::{Bitmap, Rect};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::Instant;

thread_local! {
    static SETTINGS: RefCell<Settings> = RefCell::new(Settings::default());
    /// A snip is between its hotkey and the clipboard. A second press is ignored.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// The snip was called off while the screens were still freezing.
    static DROPPED: Cell<bool> = const { Cell::new(false) };
    static PRESSES: RefCell<Presses> = const { RefCell::new(Presses::new()) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _: &NSNotification) {
            started(self.mtm());
        }

        /// Opening jshot again, from Finder or Spotlight, shows its settings.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self, _: &NSApplication, _: bool) -> bool {
            ui::settings::show(self.mtm());
            false
        }

        /// A recording is saved before jshot goes.
        #[unsafe(method(applicationShouldTerminate:))]
        fn may_quit(&self, app: &NSApplication) -> NSApplicationTerminateReply {
            let app = app.retain();
            if record::finish_then(self.mtm(), move || app.replyToApplicationShouldTerminate(true)) {
                NSApplicationTerminateReply::TerminateLater
            } else {
                NSApplicationTerminateReply::TerminateNow
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn quitting(&self, _: &NSNotification) {
            updates::finish();
        }
    }
);

pub fn run(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // jshot is dark, also on a light Mac.
    app.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}

fn started(mtm: MainThreadMarker) {
    if install::hand_over(mtm) {
        return;
    }
    let saved = std::fs::read_to_string(sys::settings_file());
    let first_run = saved.is_err();
    SETTINGS.set(saved.map_or_else(|_| Settings::default(), |s| Settings::from_json(&s)));
    ui::menu::install(mtm);
    hotkeys::start(|slot, at| {
        let mtm = MainThreadMarker::new().unwrap();
        match slot {
            hotkeys::Slot::Snip => pressed(mtm, at),
            hotkeys::Slot::Copy | hotkeys::Slot::CopyAlt => ui::popup::copy(mtm),
            hotkeys::Slot::Leave => ui::recorder::draw(mtm, false),
            hotkeys::Slot::Undo => ui::sketch::undo(),
        }
    });
    hotkeys::set(hotkeys::Slot::Snip, Some(settings().hotkey));
    updates::start();
    if first_run {
        save(settings()); // so that the next launch is not the first one again
    }
    if let Some(place) = updates::settings_before() {
        ui::settings::show_at(mtm, Some(place));
    } else if first_run || updates::was_by_hand() || !(permissions::can_capture() || updates::was_quiet()) {
        ui::settings::show(mtm);
    }
}

/// Whether nothing is going on, so that an update may restart jshot.
pub fn is_idle() -> bool {
    !BUSY.get() && record::is_off() && ui::is_idle()
}

// ---- Settings ------------------------------------------------------------

pub fn settings() -> Settings {
    SETTINGS.with_borrow(Settings::clone)
}

fn save(s: Settings) {
    let file = sys::settings_file();
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    if let Err(e) = std::fs::write(&file, s.to_json()) {
        eprintln!("jshot: could not save settings: {e}");
    }
    SETTINGS.set(s);
}

/// Changes the snip shortcut. Returns false, and keeps the old one, if macOS
/// will not give it to us.
pub fn set_hotkey(key: Hotkey) -> bool {
    let old = settings();
    if !key.is_safe() || !hotkeys::set(hotkeys::Slot::Snip, Some(key)) {
        hotkeys::set(hotkeys::Slot::Snip, Some(old.hotkey));
        return false;
    }
    save(Settings { hotkey: key, ..old });
    true
}

/// Turns the snip shortcut off while a new one is being recorded, so that
/// pressing the current one does not start a snip.
pub fn pause_hotkey(paused: bool) {
    hotkeys::set(hotkeys::Slot::Snip, (!paused).then(|| settings().hotkey));
}

pub fn set_menu_bar(on: bool) {
    save(Settings { menu_bar: on, ..settings() });
    ui::menu::refresh();
}

pub fn set_trash_videos(on: bool) {
    save(Settings { trash_videos: on, ..settings() });
}

pub fn set_fade_bar(on: bool) {
    save(Settings { fade_bar: on, ..settings() });
}

pub fn set_draw(on: bool) {
    save(Settings { draw: on, ..settings() });
}

pub fn set_voice(on: bool) {
    save(Settings { voice: on, ..settings() });
}

pub fn set_auto_update(on: bool) {
    save(Settings { auto_update: on, ..settings() });
}

// ---- The shortcut --------------------------------------------------------

/// One press snips. Two quick ones record the screen instead. During a recording
/// one pauses or goes on, and two stop. The first press always counts at once: it
/// never waits to see whether a second one comes.
fn pressed(mtm: MainThreadMarker, at: f64) {
    let now = match () {
        _ if record::active() => Now::Recording,
        _ if BUSY.get() => Now::Snipping,
        _ => Now::Idle,
    };
    match PRESSES.with_borrow_mut(|p| p.press(at, now)) {
        Press::Snip => snip(mtm),
        Press::Record => {
            drop_snip(mtm);
            record::start(mtm);
        }
        Press::Pause => record::pause_or_go_on(mtm),
        Press::Stop => record::stop_at_last_press(mtm),
        Press::Nothing => {}
    }
}

fn drop_snip(mtm: MainThreadMarker) {
    if ui::overlay::visible() {
        ui::overlay::cancel(mtm);
    } else {
        DROPPED.set(BUSY.get());
    }
}

// ---- Snip ----------------------------------------------------------------

/// Set `JSHOT_TRACE=1` to print how long each step takes.
pub fn trace(what: &str, since: Instant) {
    if std::env::var_os("JSHOT_TRACE").is_some() {
        eprintln!("jshot: {what} {:.1} ms", since.elapsed().as_secs_f64() * 1000.0);
    }
}

/// Freezes the screens and lets the user pick.
pub fn snip(mtm: MainThreadMarker) {
    if BUSY.get() {
        return;
    }
    if !permissions::can_capture() {
        return ui::settings::show(mtm);
    }
    BUSY.set(true);
    DROPPED.set(false);
    ui::popup::close(mtm);
    let start = Instant::now();
    let screens = sys::screens(mtm);
    in_background(
        move || capture::freeze(&screens),
        move |frozen| match frozen {
            _ if DROPPED.take() => done(),
            Ok(f) => {
                trace("frozen", start);
                ui::overlay::show(mtm, f, move |f, target| picked(mtm, f, target));
                trace("overlay up", start);
            }
            Err(e) => failed(mtm, e),
        },
    );
}

/// The overlay is gone. `None` means the user cancelled.
fn picked(mtm: MainThreadMarker, frozen: Frozen, target: Option<Target>) {
    let Some(target) = target else { return done() };
    let start = Instant::now();
    let near = match target {
        Target::Area(r) => r,
        Target::Window(id) => frozen.windows.iter().find(|w| w.id == id).map_or(Rect::default(), |w| w.frame),
        Target::Screen(i) => frozen.frames[i].screen.frame,
    };
    in_background(
        move || {
            let b = Arc::new(pixels(&frozen, target)?);
            let png = b.to_png().map_err(|e| capture::Error::Failed(e.to_string()))?;
            Ok((b, png))
        },
        move |r: Result<(Arc<Bitmap>, Vec<u8>), capture::Error>| match r {
            Ok((b, png)) => {
                pasteboard::copy_png(&png);
                trace("copied", start);
                ui::popup::show(mtm, b, near);
                done();
            }
            Err(e) => failed(mtm, e),
        },
    );
}

fn pixels(f: &Frozen, target: Target) -> Result<Bitmap, capture::Error> {
    let gone = || capture::Error::Failed("That part of the screen is no longer available.".into());
    match target {
        Target::Area(r) => {
            let frame = f.frames.iter().find(|x| !x.screen.frame.intersect(&r).is_empty()).ok_or_else(gone)?;
            frame.crop(&r).ok_or_else(gone)
        }
        Target::Window(id) => capture::window(&f.content, id).or_else(|_| {
            // Menus and pop-ups may already have closed. The frozen screen still has them.
            let w = f.windows.iter().find(|w| w.id == id).ok_or_else(gone)?;
            pixels(f, Target::Area(w.frame))
        }),
        Target::Screen(i) => Ok(f.frames[i].bitmap()),
    }
}

fn done() {
    BUSY.set(false);
    sys::trim_memory();
}

fn failed(mtm: MainThreadMarker, e: capture::Error) {
    done();
    match e {
        capture::Error::Permission => ui::settings::show(mtm),
        capture::Error::Failed(why) => {
            eprintln!("jshot: the snip failed: {why}");
            ui::alert(mtm, "Couldn’t take screenshot", &why);
        }
    }
}

/// Puts an edited snip on the clipboard. `then` runs once it is there.
pub fn copy(b: Bitmap, then: impl FnOnce() + 'static) {
    in_background(
        move || b.to_png(),
        move |png| {
            if let Ok(png) = png {
                pasteboard::copy_png(&png);
            }
            then();
            sys::trim_memory();
        },
    );
}
