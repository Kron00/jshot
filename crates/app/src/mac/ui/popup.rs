//! The optional popup after a snip: Edit, or Command-C.
use jshot_core::{Bitmap, Rect};
use objc2::MainThreadMarker;
use std::sync::Arc;

pub fn show(_mtm: MainThreadMarker, _snip: Arc<Bitmap>, _near: Rect) {}
/// Command-C or Control-C was pressed while the popup is up.
pub fn copy(_mtm: MainThreadMarker) {}
pub fn close(_mtm: MainThreadMarker) {}
