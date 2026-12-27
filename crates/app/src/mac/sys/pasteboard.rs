//! The clipboard.

use objc2::runtime::ProtocolObject;
use objc2_app_kit::*;
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use std::path::Path;

/// Every Mac app that takes images takes PNG.
pub fn copy_png(png: &[u8]) -> bool {
    let p = NSPasteboard::generalPasteboard();
    p.clearContents();
    p.setData_forType(Some(&NSData::with_bytes(png)), unsafe { NSPasteboardTypePNG })
}

/// Puts a file on the clipboard, as Finder does. Chats and mail attach it. Where
/// only text fits, such as a terminal, its path is pasted.
pub fn copy_file(file: &Path) -> bool {
    let path = NSString::from_str(&file.to_string_lossy());
    let Some(url) = NSURL::fileURLWithPath(&path).absoluteString() else { return false };
    let item = NSPasteboardItem::new();
    unsafe {
        item.setString_forType(&url, NSPasteboardTypeFileURL);
        item.setString_forType(&path, NSPasteboardTypeString);
    }
    let p = NSPasteboard::generalPasteboard();
    p.clearContents();
    p.writeObjects(&NSArray::from_retained_slice(&[ProtocolObject::from_retained(item)]))
}
