//! The crate's typed errors. Each message is defined here once (the rest of the crate's String errors: #237).
use std::fmt;

/// A command or feature that only works on macOS, asked for on another system. The field names it.
#[derive(Debug)]
pub struct Unsupported<'a>(pub &'a str);

impl fmt::Display for Unsupported<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: macOS only, not supported on this system yet. Run it on a Mac, or follow \
             https://github.com/ozenhq/ozen/issues/215",
            self.0
        )
    }
}

impl std::error::Error for Unsupported<'_> {}

impl From<Unsupported<'_>> for String {
    fn from(e: Unsupported<'_>) -> String {
        e.to_string()
    }
}

/// A process that a stop or pause did not reach.
#[derive(Debug)]
pub struct StopFailed(pub u32);

impl fmt::Display for StopFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not stop ozen process {}: it may have exited already, or this user may not stop it. \
             Check the system's process list",
            self.0
        )
    }
}

impl std::error::Error for StopFailed {}

/// The disk's free space is read with `df`, which Windows lacks.
#[derive(Debug)]
pub struct NoDiskCheck;

impl fmt::Display for NoDiskCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("low-disk warning is off on Windows: watch the free space yourself")
    }
}

impl std::error::Error for NoDiskCheck {}

/// A folder could not go on the PATH of `program`; it runs with the inherited one.
#[derive(Debug)]
pub struct PathNotExtended<'a>(pub &'a str, pub std::env::JoinPathsError);

impl fmt::Display for PathNotExtended<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: PATH not extended, keeping the inherited one: {}",
            self.0, self.1
        )
    }
}

impl std::error::Error for PathNotExtended<'_> {}
