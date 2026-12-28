//! The panel's log lines on stderr: `ozen app: <level>: <what>`.
use crate::error::App;
use std::any::Any;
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

/// Ends `ozen app` after the serving thread panicked. On Windows a box shows it: the terminal may be closed.
pub(super) fn crashed(payload: &(dyn Any + Send)) -> ! {
    let why = crash(payload);
    #[cfg(windows)]
    super::tray::fatal(&why);
    #[cfg(not(windows))]
    super::stop(&why);
}

/// The error for a serving thread that panicked, with the message that `JoinHandle::join` returned.
fn crash(payload: &(dyn Any + Send)) -> App {
    let text = payload.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| payload.downcast_ref::<&str>().copied());
    App::ServingStopped(text.unwrap_or("no message").to_string())
}

#[cfg(test)]
mod tests {
    use super::crash;
    use std::panic::panic_any;
    use std::thread;

    #[test]
    fn a_joined_panic_keeps_its_cause() {
        let text = |f: fn()| crash(&*thread::spawn(f).join().unwrap_err()).to_string();
        assert_eq!(
            text(|| panic!("plain")),
            "ozen app stopped: the panel crashed (plain). Run it again"
        );
        assert!(text(|| panic_any("no threads".to_string())).contains("(no threads)"));
        assert!(text(|| panic_any(7)).contains("(no message)"));
    }
}
