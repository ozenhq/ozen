//! The panel's log lines on stderr: `ozen app: <level>: <what>`.
use std::fmt::Display;

/// A failed operation: the person's request or the panel's own work did not happen.
pub(super) fn error(what: impl Display) {
    eprintln!("ozen app: error: {what}");
}

/// The panel carries on and loses no action: a health check, the tray icon.
pub(super) fn warn(what: impl Display) {
    eprintln!("ozen app: warn: {what}");
}
