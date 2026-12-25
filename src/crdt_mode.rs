//! The permissions a synced file keeps when `crdt::write_atomic_then` replaces it: the mode on Unix.
use std::fs;
use std::path::Path;

/// The permissions for the replacement of `path`; None keeps the system default for a file with none yet.
pub(crate) fn kept(path: &Path) -> Option<fs::Permissions> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // a new file gets the usual 0644
        Some(
            fs::metadata(path)
                .map_or_else(|_| fs::Permissions::from_mode(0o644), |m| m.permissions()),
        )
    }
    #[cfg(not(unix))]
    {
        fs::metadata(path).ok().map(|m| m.permissions())
    }
}
