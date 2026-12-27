//! The clipboard.

use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
use objc2_foundation::NSData;

/// Every Mac app that takes images takes PNG.
pub fn copy_png(png: &[u8]) -> bool {
    let p = NSPasteboard::generalPasteboard();
    p.clearContents();
    p.setData_forType(Some(&NSData::with_bytes(png)), unsafe { NSPasteboardTypePNG })
}
