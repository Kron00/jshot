//! The flow of a screen recording: start, stop, copy. The engine is `sys::record`.

use super::sys::capture::Error;
use super::sys::permissions::{self, Microphone};
use super::sys::record::{self as engine, Recording, Video};
use super::sys::{self, Awake, in_background, on_main, pasteboard};
use super::{app, ui};
use jshot_core::recording::Follow;
use objc2::MainThreadMarker;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub use engine::{level, sound};

enum State {
    Off,
    /// Setting `true` calls it off.
    Starting(Arc<AtomicBool>),
    On(Box<Recording>, View),
    Saving,
}

/// What a recording shows.
struct View {
    screen: sys::Screen,
    follow: Follow,
    /// On the way to another screen.
    turning: bool,
    _held: (ui::popup::Timer, Awake),
}

/// Seconds between two looks at which screen the pointer is on.
const LOOK: f64 = 0.1;

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::Off) };
    /// Tells one recording from the next, for news that arrives late.
    static TURN: Cell<u32> = const { Cell::new(0) };
    static AFTERWARDS: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// From the shortcut until the user stops it.
pub fn active() -> bool {
    STATE.with_borrow(|s| matches!(s, State::Starting(_) | State::On(..)))
}

pub fn is_off() -> bool {
    STATE.with_borrow(|s| matches!(s, State::Off))
}

/// Asks the recording that runs, if one does.
fn running<T>(ask: impl FnOnce(&Recording) -> T) -> Option<T> {
    STATE.with_borrow(|s| if let State::On(r, ..) = s { Some(ask(r)) } else { None })
}

/// How long the current recording is so far, without its pauses.
pub fn elapsed() -> Option<f64> {
    running(Recording::elapsed)
}

pub fn is_paused() -> bool {
    running(Recording::is_paused).unwrap_or(false)
}

/// Pauses the recording, or goes on with it. A pause begins at once. The recording
/// goes on, and says so, as soon as the microphone listens again.
pub fn pause_or_go_on(mtm: MainThreadMarker) {
    let since = Instant::now();
    let Some(switch) = running(Recording::toggle) else { return };
    ui::recorder::switched(mtm, None);
    let turn = TURN.get();
    in_background(
        move || switch.settle(),
        move |voice| {
            if TURN.get() == turn && active() {
                app::trace(if is_paused() { "paused" } else { "going on" }, since);
                ui::recorder::switched(mtm, Some(voice));
            }
        },
    );
}

/// Goes to the screen the pointer is on, once it stays there.
fn follow(mtm: MainThreadMarker) {
    let screens = sys::screens(mtm);
    if screens.len() < 2 {
        return;
    }
    let pointer = sys::pointer(mtm);
    let Some(screen) = screens.into_iter().find(|s| s.frame.contains(pointer)) else { return };
    let since = Instant::now();
    let camera = STATE.with_borrow_mut(|s| {
        let State::On(r, view) = s else { return None };
        let go = view.follow.stays(screen.id, since) && screen.id != view.screen.id && !view.turning;
        view.turning |= go;
        go.then(|| r.camera())
    });
    let Some(camera) = camera else { return };
    let turn = TURN.get();
    in_background(
        move || camera.turn_to(&screen),
        move |turned| {
            if TURN.get() != turn {
                return;
            }
            STATE.with_borrow_mut(|s| {
                let State::On(_, view) = s else { return };
                view.turning = false;
                match turned {
                    Ok(()) => {
                        view.screen = screen;
                        ui::recorder::moved(mtm, &screen);
                        app::trace("on another screen", since);
                    }
                    // It stays where it is, and tries again if the pointer does.
                    Err(e) => eprintln!("jshot: could not follow the pointer: {e:?}"),
                }
            });
        },
    );
}

/// Clears old videos away, unless the user wants to keep them.
pub fn tidy() {
    if app::settings().trash_videos {
        in_background(sys::trash_old_videos, |()| {});
    }
}

/// Records the screen the pointer is on, and follows it to others.
pub fn start(mtm: MainThreadMarker) {
    if !is_off() {
        return;
    }
    if !permissions::can_capture() {
        return ui::settings::show(mtm);
    }
    let pointer = sys::pointer(mtm);
    let screens = sys::screens(mtm);
    let Some(screen) = screens.iter().find(|s| s.frame.contains(pointer)).or(screens.first()).copied() else { return };
    let since = Instant::now();
    let off = Arc::new(AtomicBool::new(false));
    let turn = TURN.get().wrapping_add(1);
    TURN.set(turn);
    STATE.set(State::Starting(off.clone()));
    ui::popup::close(mtm);
    // On screen before the engine looks, or it could not be left out.
    let bar = ui::recorder::starting(mtm, &screen);
    let voice = app::settings().voice;
    let called_off = off.clone();
    in_background(
        move || {
            let microphone = voice.then(permissions::microphone);
            if called_off.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let file = sys::new_video_file().map_err(|e| Error::Failed(e.to_string()))?;
            let ended = move || on_main(move |mtm| stop_turn(mtm, turn));
            let r = engine::start((&screen, bar), &file, microphone == Some(Microphone::Ready), ended)?;
            if called_off.load(Ordering::Relaxed) {
                let _ = r.stop();
                let _ = std::fs::remove_file(&file);
                return Ok(None);
            }
            // Allowed, but it does not work: as good as none.
            let microphone = match microphone {
                Some(Microphone::Ready) if !r.has_voice() => Some(Microphone::Missing),
                m => m,
            };
            Ok(Some((r, microphone)))
        },
        move |r| match r {
            Ok(Some((r, microphone))) => {
                app::trace("recording", since);
                let looks = ui::popup::Timer::new(LOOK, true, follow);
                let follow = Follow::new(screen.id, Instant::now());
                let _held = (looks, Awake::new("Recording screen"));
                STATE.set(State::On(Box::new(r), View { screen, follow, turning: false, _held }));
                ui::recorder::started(mtm, microphone);
                if off.load(Ordering::Relaxed) {
                    stop(mtm); // in the last moment
                }
            }
            Ok(None) => over(mtm),
            Err(e) => failed(mtm, e),
        },
    );
}

/// Stops as of the press that paused the recording or went on with it: it was the
/// first of two.
pub fn stop_at_last_press(mtm: MainThreadMarker) {
    running(Recording::end_at_toggle);
    stop(mtm);
}

/// Stops, saves and copies. Does nothing if there is nothing to stop.
pub fn stop(mtm: MainThreadMarker) {
    match STATE.replace(State::Saving) {
        State::On(r, View { screen, .. }) => {
            let since = Instant::now();
            ui::recorder::stopping(mtm);
            in_background(
                move || r.stop(),
                move |video| match video {
                    Ok(v) => {
                        pasteboard::copy_file(&v.file);
                        app::trace("video copied", since);
                        finished(mtm, &v, &screen);
                    }
                    Err(e) => failed(mtm, e),
                },
            );
        }
        State::Starting(off) => {
            off.store(true, Ordering::Relaxed);
            STATE.set(State::Starting(off));
            ui::recorder::clear(mtm);
        }
        other => STATE.set(other),
    }
}

/// macOS ended the recording: the display went away, the disk is full, or the
/// user stopped it from the system's own menu. What there is gets saved.
fn stop_turn(mtm: MainThreadMarker, turn: u32) {
    if TURN.get() == turn && elapsed().is_some() {
        stop(mtm);
    }
}

/// Stops a running recording and calls `then` once it is saved. Returns false,
/// without calling it, if there is none.
pub fn finish_then(mtm: MainThreadMarker, then: impl FnOnce() + 'static) -> bool {
    if is_off() {
        return false;
    }
    AFTERWARDS.set(Some(Box::new(then)));
    stop(mtm);
    true
}

fn finished(mtm: MainThreadMarker, video: &Video, screen: &sys::Screen) {
    over(mtm);
    if !ui::overlay::visible() {
        ui::popup::show_video(mtm, video, screen.frame);
    }
}

fn failed(mtm: MainThreadMarker, e: Error) {
    over(mtm);
    match e {
        Error::Permission => ui::settings::show(mtm),
        Error::Failed(why) => {
            eprintln!("jshot: the recording failed: {why}");
            ui::alert(mtm, "Recording failed", &why);
        }
    }
}

fn over(mtm: MainThreadMarker) {
    STATE.set(State::Off);
    ui::recorder::clear(mtm);
    sys::trim_memory();
    tidy();
    if let Some(then) = AFTERWARDS.take() {
        then();
    }
}
