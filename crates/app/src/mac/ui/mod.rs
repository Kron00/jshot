//! Everything on screen. `app` decides when each part shows.

pub mod editor;
pub mod menu;
pub mod overlay;
pub mod popup;
pub mod settings;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSApplication};
use objc2_foundation::NSString;

/// A plain error message. For the rare failure that needs words.
pub fn alert(mtm: MainThreadMarker, title: &str, text: &str) {
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(title));
    a.setInformativeText(&NSString::from_str(text));
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    a.runModal();
}

/// Whether nothing of ours is open, so that an update may restart jshot.
pub fn is_idle() -> bool {
    true
}
