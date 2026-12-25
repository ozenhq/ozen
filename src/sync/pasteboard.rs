//! The clipboard that carries a pairing code (pair.rs): macOS's general pasteboard, marked concealed so
//! clipboard managers skip it. Off macOS there is no such clipboard here, so pairing says so.
#[cfg(target_os = "macos")]
use super::pair::CONCEALED;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSData, NSString};

/// Puts `code` on the general clipboard, concealed; returns its change count after.
#[cfg(target_os = "macos")]
pub fn put(code: &str) -> Result<isize, String> {
    put_on(&NSPasteboard::generalPasteboard(), code)
}

/// Clears the general clipboard if nothing was copied since `count`.
#[cfg(target_os = "macos")]
pub fn forget(count: isize) -> bool {
    forget_on(&NSPasteboard::generalPasteboard(), count)
}

/// Puts `code` on `pb`, marked concealed; returns the pasteboard's change count after.
#[cfg(target_os = "macos")]
pub fn put_on(pb: &NSPasteboard, code: &str) -> Result<isize, String> {
    pb.clearContents();
    let ok = pb.setString_forType(&NSString::from_str(code), unsafe { NSPasteboardTypeString })
        && pb.setData_forType(Some(&NSData::new()), &NSString::from_str(CONCEALED));
    if !ok {
        pb.clearContents();
        return Err("couldn't copy the pairing code to the clipboard".into());
    }
    Ok(pb.changeCount())
}

/// Clears `pb` if nothing was copied since `count` (so a later copy of the user's own stays).
#[cfg(target_os = "macos")]
pub fn forget_on(pb: &NSPasteboard, count: isize) -> bool {
    let same = pb.changeCount() == count;
    if same {
        pb.clearContents();
    }
    same
}

/// Off macOS there is no clipboard for the code: pairing stops here.
#[cfg(not(target_os = "macos"))]
pub fn put(_code: &str) -> Result<isize, String> {
    Err("pairing needs the macOS clipboard: not supported on this system yet".into())
}

/// Off macOS there is no clipboard to clear.
#[cfg(not(target_os = "macos"))]
pub fn forget(_count: isize) -> bool {
    false
}
