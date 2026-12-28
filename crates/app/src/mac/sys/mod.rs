//! Thin wrappers around the macOS services jshot uses. No UI in here.

pub mod capture;
pub mod hotkeys;
pub mod image;
pub mod pasteboard;
pub mod permissions;
pub mod record;
pub mod render;
pub mod self_test;

use dispatch2::DispatchQueue;
use jshot_core::geometry::{Point, Rect, pt, rect};
use jshot_core::recording::{is_outdated, video_name};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSEvent, NSScreen, NSWorkspace};
use objc2_core_foundation::{CFBoolean, CFString, CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSActivityOptions, NSArray, NSFileManager, NSNumber, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSString,
    NSURL, ns_string,
};
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

/// Lets a value cross threads. Only for values that are handed over whole, and
/// for main-thread callbacks that a worker carries but never calls.
pub struct Handoff<T>(T);
unsafe impl<T> Send for Handoff<T> {}
impl<T> Handoff<T> {
    pub fn new(v: T) -> Handoff<T> {
        Handoff(v)
    }
    pub fn take(self) -> T {
        self.0
    }
}

/// Runs `f` on the main thread, soon.
pub fn on_main(f: impl FnOnce(MainThreadMarker) + 'static) {
    let f = Handoff(f);
    DispatchQueue::main().exec_async(move || f.take()(MainThreadMarker::new().unwrap()));
}

/// Runs `work` on a new thread, then `done` with its result on the main thread.
pub fn in_background<T: 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let done = Handoff(done);
    std::thread::spawn(move || {
        let v = Handoff(objc2::rc::autoreleasepool(|_| work()));
        on_main(move |_| done.take()(v.take()));
    });
}

// ---- Coordinates ---------------------------------------------------------
//
// AppKit puts the origin at the bottom-left of the main screen. jshot uses the
// top-left, as CoreGraphics and ScreenCaptureKit do.

fn primary_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height)
}

pub fn from_ns(r: NSRect, mtm: MainThreadMarker) -> Rect {
    rect(r.origin.x, primary_height(mtm) - r.origin.y - r.size.height, r.size.width, r.size.height)
}

pub fn to_ns(r: &Rect, mtm: MainThreadMarker) -> NSRect {
    cg_rect(&rect(r.x, primary_height(mtm) - r.y - r.h, r.w, r.h))
}

pub fn point_from_ns(p: NSPoint, mtm: MainThreadMarker) -> Point {
    pt(p.x, primary_height(mtm) - p.y)
}

pub fn cg_rect(r: &Rect) -> CGRect {
    CGRect { origin: CGPoint { x: r.x, y: r.y }, size: CGSize { width: r.w, height: r.h } }
}

pub fn from_cg(r: CGRect) -> Rect {
    rect(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

pub fn pointer(mtm: MainThreadMarker) -> Point {
    point_from_ns(NSEvent::mouseLocation(), mtm)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub id: u32,
    /// Global points, top-left origin.
    pub frame: Rect,
    /// Pixels per point.
    pub scale: f64,
}

pub fn screens(mtm: MainThreadMarker) -> Vec<Screen> {
    NSScreen::screens(mtm)
        .iter()
        .filter_map(|s| {
            let id = s.deviceDescription().objectForKey(ns_string!("NSScreenNumber"))?;
            let id = id.downcast::<NSNumber>().ok()?.unsignedIntValue();
            Some(Screen { id, frame: from_ns(s.frame(), mtm), scale: s.backingScaleFactor() })
        })
        .collect()
}

/// The AppKit screen for one of ours, for placing windows.
pub fn ns_screen(id: u32, mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    NSScreen::screens(mtm).iter().find(|s| {
        let n = s.deviceDescription().objectForKey(ns_string!("NSScreenNumber"));
        n.and_then(|n| n.downcast::<NSNumber>().ok()).is_some_and(|n| n.unsignedIntValue() == id)
    })
}

// ---- Files and links -----------------------------------------------------

pub fn settings_file() -> PathBuf {
    let dir = std::env::home_dir().unwrap_or_else(|| "/".into()).join("Library/Application Support/jshot");
    dir.join("settings.json")
}

fn videos() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| "/".into()).join("Movies/jshot")
}

/// A new file in the Movies folder for a recording that starts now. The name has
/// no spaces, which some upload forms do not like.
pub fn new_video_file() -> std::io::Result<PathBuf> {
    let dir = videos();
    std::fs::create_dir_all(&dir)?;
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&libc::time(null_mut()), &mut t) };
    let time = [t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec];
    Ok((1..).map(|n| dir.join(video_name(time, n))).find(|f| !f.exists()).expect("a free name"))
}

/// Moves videos that are older than a week to the Trash. Call it on a worker thread.
pub fn trash_old_videos() {
    let Ok(files) = std::fs::read_dir(videos()) else { return };
    for f in files.flatten() {
        // This does not follow links: only a real file is one of ours.
        let made = f.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok());
        let age = made.and_then(|t| t.elapsed().ok()).unwrap_or_default();
        if is_outdated(&f.file_name().to_string_lossy(), age) {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&f.path().to_string_lossy()));
            // If it cannot go to the Trash, it stays.
            if let Err(e) = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None) {
                eprintln!("jshot: an old video stays: {}", e.localizedDescription());
            }
        }
    }
}

pub fn show_in_finder(file: &Path) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
}

pub fn open_url(url: &str) -> bool {
    NSURL::URLWithString(&NSString::from_str(url)).is_some_and(|u| NSWorkspace::sharedWorkspace().openURL(&u))
}

// ---- Staying awake -------------------------------------------------------

/// Keeps the display on, for as long as it lives.
pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Awake {
    pub fn new(why: &str) -> Awake {
        let options = NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled;
        Awake(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &NSString::from_str(why)))
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // Safety: this came from `beginActivityWithOptions_reason`.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

// ---- The cursor ----------------------------------------------------------

/// Whether jshot may change the cursor over its own windows while another app is in front.
/// macOS has no public way. It is looked up by name, so without it the arrow just stays.
pub fn cursor_in_background(on: bool) {
    type Connection = unsafe extern "C" fn() -> i32;
    type Set = unsafe extern "C" fn(i32, i32, *const CFString, *const CFBoolean) -> i32;
    let find = |name: &CStr| unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    let (connection, set) = (find(c"_CGSDefaultConnection"), find(c"CGSSetConnectionProperty"));
    if connection.is_null() || set.is_null() {
        return;
    }
    // Safety: not documented, but these are the types that other apps call them with.
    unsafe {
        let connection = std::mem::transmute::<*mut libc::c_void, Connection>(connection);
        let set = std::mem::transmute::<*mut libc::c_void, Set>(set);
        let me = connection();
        set(me, me, &*CFString::from_static_str("SetsCursorInBackground"), CFBoolean::new(on));
    }
}

// ---- Memory --------------------------------------------------------------

unsafe extern "C" {
    fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
}

/// Gives freed memory back to the system. Call after closing something big.
pub fn trim_memory() {
    DispatchQueue::main().exec_async(|| {
        unsafe { malloc_zone_pressure_relief(null_mut(), 0) };
    });
}
