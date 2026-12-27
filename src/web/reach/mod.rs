//! Windows: runs the tray after the panel address was written, or not. Picks quit, keep serving, or stop.
//! The record-mode watcher starts only when the panel is reachable: a tray icon, or a try to open the browser
//! (when that fails, a message box shows the address).
use super::log;
use crate::error::{App, NoTray, Reach};
use std::io;

/// What `run()` does when the tray returns.
pub enum End {
    /// Quit in the tray: the process ends.
    Quit,
    /// Keep serving. The cause is the tray's error.
    Serve(NoTray),
    /// Stop. The cause is the tray's error, then the message to show.
    Stop(NoTray, App),
}

/// Opens the browser, runs `tray` and starts `watch` once the panel is reachable. `log` gets the address messages.
/// `open` is Some when the browser may be opened (no `OZEN_NO_BROWSER`); it runs after `watch`, as before.
pub fn with_tray(
    mut unshown: Option<io::Error>,
    open: Option<impl FnOnce()>,
    watch: impl FnOnce(),
    tray: impl FnOnce(&mut dyn FnMut()) -> Result<(), NoTray>,
    mut log: impl FnMut(App),
) -> End {
    let browser = open.is_some();
    let reachable = unshown.is_none() || browser;
    let mut watch = Some(watch);
    let mut start = || {
        if let Some(w) = watch.take() {
            w()
        }
    };
    if reachable {
        start();
    }
    if let Some(open) = open {
        open();
    }
    let ran = tray(&mut || {
        start();
        if let Some(e) = unshown.take() {
            log(App::AddressNotShown(e, Reach::Tray));
        }
    });
    match ran {
        Ok(()) => End::Quit,
        Err(t) => match unshown {
            Some(e) if !browser => End::Stop(t, App::AddressNotShown(e, Reach::Nothing)),
            Some(e) => {
                log(App::AddressNotShown(e, Reach::Browser));
                End::Serve(t)
            }
            None => End::Serve(t),
        },
    }
}

/// Acts on how the tray ended. True: Quit, the caller returns. Serve logs the cause. Stop logs it, then calls `stop`.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows run calls it
pub fn finish(end: End, stop: impl FnOnce(&App)) -> bool {
    match end {
        End::Quit => return true,
        End::Serve(e) => log::warn(App::StillRuns(e)),
        End::Stop(e, why) => {
            log::error(e);
            stop(&why)
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_icon() -> NoTray {
        NoTray("boom".into())
    }

    fn cause() -> io::Error {
        io::Error::other("disk full")
    }

    #[test]
    fn a_tray_icon_after_a_failed_write_says_to_open_it_from_the_tray() {
        let mut logged = Vec::new();
        let mut watched = false;
        let end = with_tray(
            Some(cause()),
            None::<fn()>,
            || watched = true,
            |shown| {
                shown();
                Ok::<(), NoTray>(())
            },
            |e| logged.push(e.to_string()),
        );
        assert!(matches!(end, End::Quit));
        assert!(watched);
        assert_eq!(
            logged,
            ["the panel address was not written (disk full): open it from the tray icon"]
        );
    }

    #[test]
    fn no_tray_icon_with_a_browser_keeps_serving_and_does_not_name_the_tray() {
        let mut logged = Vec::new();
        let mut watched = false;
        let mut opened = false;
        let end = with_tray(
            Some(cause()),
            Some(|| opened = true),
            || watched = true,
            |_| Err(no_icon()),
            |e| logged.push(e.to_string()),
        );
        assert!(matches!(end, End::Serve(NoTray(_))));
        assert!(watched);
        assert!(opened);
        assert_eq!(
            logged,
            [
                "the panel address was not written (disk full): use the browser page or the message box that shows the address"
            ]
        );
    }

    #[test]
    fn no_tray_icon_and_no_browser_stops_and_never_starts_the_watcher() {
        let mut logged = Vec::new();
        let mut watched = false;
        let end = with_tray(
            Some(cause()),
            None::<fn()>,
            || watched = true,
            |_| Err(no_icon()),
            |e| logged.push(e.to_string()),
        );
        match end {
            End::Stop(t, why) => {
                assert_eq!(t.0, "boom");
                assert_eq!(
                    why.to_string(),
                    "ozen app stopped: its address was not written (disk full). Run it again with its output open"
                );
            }
            _ => panic!("the panel must stop"),
        }
        assert!(!watched);
        assert!(logged.is_empty());
    }

    #[test]
    fn finish_stops_only_on_stop_and_returns_true_only_on_quit() {
        let mut stopped = 0;
        assert!(finish(End::Quit, |_| stopped += 1));
        assert!(!finish(End::Serve(no_icon()), |_| stopped += 1));
        assert_eq!(stopped, 0);
        assert!(!finish(End::Stop(no_icon(), App::Running), |_| stopped += 1));
        assert_eq!(stopped, 1);
        assert_eq!(
            App::StillRuns(no_icon()).to_string(),
            "no tray icon: boom; the panel still runs"
        );
    }
}
