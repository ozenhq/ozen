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
