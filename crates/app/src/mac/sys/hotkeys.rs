//! System-wide shortcuts through Carbon, the one API that needs no permission
//! and costs nothing while idle.

use jshot_core::hotkey::Hotkey;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::null_mut;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        types: *const EventTypeSpec,
        data: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(key: *mut c_void) -> i32;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        kind: u32,
        out_kind: *mut u32,
        size: usize,
        out_size: *mut usize,
        out: *mut c_void,
    ) -> i32;
    fn GetEventTime(event: *mut c_void) -> f64;
}

const fn code(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

/// Which shortcut was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Slot {
    /// Start a snip.
    Snip,
    /// Command-C while the popup is up.
    Copy,
    /// Control-C while the popup is up.
    CopyAlt,
    /// Escape while the user draws on the screen.
    Leave,
    /// Command-Z while the user draws on the screen.
    Undo,
}

const SLOTS: [Slot; 5] = [Slot::Snip, Slot::Copy, Slot::CopyAlt, Slot::Leave, Slot::Undo];

struct State {
    keys: [*mut c_void; SLOTS.len()],
    pressed: Option<fn(Slot, f64)>,
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State { keys: [null_mut(); SLOTS.len()], pressed: None }) };
}

extern "C" fn handler(_: *mut c_void, event: *mut c_void, _: *mut c_void) -> i32 {
    let mut id = EventHotKeyId { signature: 0, id: 0 };
    let size = size_of::<EventHotKeyId>();
    let out = (&raw mut id).cast();
    let r = unsafe { GetEventParameter(event, code(b"----"), code(b"hkid"), null_mut(), size, null_mut(), out) };
    // Copied out first: the callback may change shortcuts.
    let pressed = STATE.with_borrow(|s| s.pressed);
    if let (0, Some(f), Some(slot)) = (r, pressed, SLOTS.get(id.id as usize)) {
        f(*slot, unsafe { GetEventTime(event) });
    }
    0
}

/// Installs the handler. Call once, on the main thread. It also gets the time the
/// key went down, in seconds since the Mac started: we may have been busy since.
pub fn start(pressed: fn(Slot, f64)) {
    STATE.with_borrow_mut(|s| s.pressed = Some(pressed));
    let kind = EventTypeSpec { class: code(b"keyb"), kind: 5 }; // kEventHotKeyPressed
    unsafe { InstallEventHandler(GetApplicationEventTarget(), handler, 1, &kind, null_mut(), null_mut()) };
}

/// Sets or clears one shortcut. Returns false if macOS refused it.
pub fn set(slot: Slot, key: Option<Hotkey>) -> bool {
    STATE.with_borrow_mut(|s| {
        let held = &mut s.keys[slot as usize];
        if !held.is_null() {
            unsafe { UnregisterEventHotKey(*held) };
            *held = null_mut();
        }
        let Some(key) = key else { return true };
        let id = EventHotKeyId { signature: code(b"jsht"), id: slot as u32 };
        let target = unsafe { GetApplicationEventTarget() };
        unsafe { RegisterEventHotKey(key.code as u32, key.carbon_modifiers(), id, target, 0, held) == 0 }
    })
}
