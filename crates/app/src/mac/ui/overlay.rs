//! The frozen screen the user picks from.
use crate::mac::sys::capture::Frozen;
use jshot_core::selection::Target;
use objc2::MainThreadMarker;

/// Covers every display with its frozen image and runs the snip gesture.
/// Calls `done` once, after the overlay is gone. `None` means cancelled.
pub fn show(_mtm: MainThreadMarker, frozen: Frozen, done: impl FnOnce(Frozen, Option<Target>) + 'static) {
    done(frozen, Some(Target::Screen(0)));
}
