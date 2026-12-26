//! What differs between operating systems: file stamps (a file's identity and modified time), and how a
//! process is detached or kept from core files.
use std::fs::Metadata;
use std::process::Command;
use std::time::UNIX_EPOCH;

/// A file's identity: its inode on Unix. None where the platform has none; callers then compare by content.
pub(crate) fn file_id(m: &Metadata) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(m.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        None
    }
}

/// The modified time as (seconds, nanoseconds) since the Unix epoch; (0, 0) when the platform has none.
pub(crate) fn mtime(m: &Metadata) -> (i64, i64) {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or((0, 0), |d| {
            (d.as_secs() as i64, i64::from(d.subsec_nanos()))
        })
}

/// Makes `c` start in its own process group (Unix) or with no console window (Windows), so it outlives
/// whoever started it: a closing shell, or the menu bar app.
pub(crate) fn detach(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000; // children such as ffmpeg get no window either
        no_inherited_std_handles();
        c.creation_flags(CREATE_NO_WINDOW)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0)
    }
}

/// Keeps this process's standard handles out of its children: a child that inherits a caller's pipe holds it open,
/// so the caller never sees the end of the output.
#[cfg(windows)]
fn no_inherited_std_handles() {
    const HANDLE_FLAG_INHERIT: u32 = 1;
    const INVALID_HANDLE_VALUE: isize = -1;
    unsafe extern "system" {
        fn GetStdHandle(id: u32) -> *mut std::ffi::c_void;
        fn SetHandleInformation(h: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
    }
    for id in [-10i32, -11, -12] {
        // SAFETY: plain values in, and a handle we only change the inherit flag of; a missing one is skipped.
        unsafe {
            let h = GetStdHandle(id as u32);
            if !h.is_null() && h as isize != INVALID_HANDLE_VALUE {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// Stops a crash from writing this process's memory to a core file, where the vault key could be read (OFE-60).
pub(crate) fn no_core_files() {
    #[cfg(unix)]
    {
        let none = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: setrlimit only reads `none`
        unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
    }
}
