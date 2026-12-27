//! The settings window, which is also the first-run screen.
use objc2::MainThreadMarker;

pub fn show(_mtm: MainThreadMarker) {}
/// The update status or the permission changed. Does nothing if the window is closed.
pub fn refresh(_mtm: MainThreadMarker) {}
