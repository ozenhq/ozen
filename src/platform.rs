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

/// Makes `c` start in its own process group (Unix) or detached from this console (Windows), so it outlives
/// whoever started it: a closing shell, or the menu bar app.
pub(crate) fn detach(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        c.creation_flags(DETACHED_PROCESS)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0)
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
