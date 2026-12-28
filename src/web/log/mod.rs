//! The panel's log lines on stderr: `ozen app: <level>: <what>`.
use crate::error::App;
use std::any::Any;
use std::convert::Infallible;
use std::fmt::Display;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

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

/// Runs `serve` and ends `ozen app` when it stops: a panic or an error. It runs on the serving thread itself,
/// because on Windows the main thread is busy with the tray icon. On Windows a box shows it: the terminal may be closed.
pub(super) fn serving(serve: impl FnOnce() -> io::Result<Infallible>) -> ! {
    let why = ended(catch_unwind(AssertUnwindSafe(serve)));
    #[cfg(windows)]
    super::tray::fatal(&why);
    #[cfg(not(windows))]
    super::stop(&why);
}

/// The error for a serving thread that ended: a panic, or an error from accepting connections.
fn ended(outcome: Result<io::Result<Infallible>, Box<dyn Any + Send>>) -> App {
    match outcome {
        Err(payload) => crash(&*payload),
        Ok(Err(e)) => App::NotAccepting(e),
        Ok(Ok(never)) => match never {},
    }
}

/// The error for a serving thread that panicked, with the message the panic carried.
fn crash(payload: &(dyn Any + Send)) -> App {
    let text = payload.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| payload.downcast_ref::<&str>().copied());
    App::ServingStopped(text.unwrap_or("no message").to_string())
}

#[cfg(test)]
mod tests {
    use super::ended;
    use std::io;
    use std::panic::panic_any;
    use std::thread;

    #[test]
    fn a_joined_panic_keeps_its_cause() {
        let text = |f: fn()| ended(Err(thread::spawn(f).join().unwrap_err())).to_string();
        assert_eq!(
            text(|| panic!("plain")),
            "ozen app stopped: the panel crashed (plain). A recording may still run: `ozen stop` ends it. Run `ozen app` again"
        );
        assert!(text(|| panic_any("no threads".to_string())).contains("(no threads)"));
        assert!(text(|| panic_any(7)).contains("(no message)"));
    }

    #[test]
    fn an_accept_error_keeps_its_cause() {
        let text = ended(Ok(Err(io::Error::other("too many open files")))).to_string();
        assert_eq!(
            text,
            "ozen app stopped: it cannot accept connections: too many open files. A recording may still run: `ozen stop` ends it. Run `ozen app` again"
        );
    }
}
