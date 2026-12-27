//! The panel's log lines on stderr: `ozen app: <level>: <what>`.
use std::fmt::Display;
use std::io::{self, Write};

/// A failed operation: the person's request or the panel's own work did not happen.
pub(super) fn error(what: impl Display) {
    line("error", what);
}

/// The panel carries on and loses no action: a health check, the tray icon.
pub(super) fn warn(what: impl Display) {
    line("warn", what);
}

/// Never panics: a closed stderr must not stop the panel before a message box shows.
fn line(level: &str, what: impl Display) {
    // the line has nowhere else to go when stderr is closed
    let _ = writeln!(io::stderr(), "ozen app: {level}: {what}");
}
