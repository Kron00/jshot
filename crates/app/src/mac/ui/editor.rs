//! A small window for marking up a snip.
use jshot_core::Bitmap;
use objc2::MainThreadMarker;
use std::sync::Arc;

pub fn open(_mtm: MainThreadMarker, _snip: Arc<Bitmap>) {}
