//! The record mode in the panel: Always (record until you stop) or Meetings (record while a meeting app uses the mic).
//! A thread decides every 2 s with the rules of src/auto.rs, as the macOS app does, so a manual Pause or Stop sticks.
//! The mode is the file `record-mode` in the data folder.
use super::cli::{Out, ozen_run};
use super::{Panel, Reply, refuse};
use crate::auto::{self, Act, Facts, Memory};
use crate::error;
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FILE: &str = "record-mode";
const EVERY: Duration = Duration::from_secs(2);

/// What the watcher keeps: its decision memory, and the last automatic start or stop that failed.
#[derive(Default)]
pub struct State {
    pub memory: Memory,
    pub error: Option<String>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The saved mode: "meetings", or "always" when the file is missing or says anything else.
pub fn saved() -> &'static str {
    match fs::read_to_string(FILE) {
        Ok(text) if text.trim() == "meetings" => "meetings",
        _ => "always",
    }
}

/// The watcher thread: a decision every 2 s, and at once after a mode change (`woken`).
pub fn watch(state: &Mutex<State>, woken: &Receiver<()>) {
    let launched = Instant::now();
    loop {
        tick(
            state,
            saved(),
            now(),
            launched.elapsed().as_secs_f64(),
            cfg!(windows),
            ozen_run,
        );
        let _ = woken.recv_timeout(EVERY);
    }
}

/// One decision. `status` gives the recorder's state. With `watch_mic` (Windows), `mic` gives the meeting app.
/// Runs `start` or `stop` only when the decision flips. A failed `status` does nothing.
pub fn tick(
    state: &Mutex<State>,
    mode: &str,
    now: f64,
    since_launch: f64,
    watch_mic: bool,
    run: impl Fn(&[&str]) -> io::Result<Out>,
) {
    let recorder = match run(&["status"]) {
        Ok(out) if out.ok => out.out.trim().to_string(),
        _ => return,
    };
    let mic_app = if watch_mic { meeting_app(&run) } else { None };
    // the lock is released before the command runs: a slow start must not hold up the panel's state
    let verb = {
        let mut st = lock(state);
        let facts = Facts {
            now,
            since_launch,
            mic_app: mic_app.as_deref(),
            place: None,
            located: false,
            places_set: false,
            mode,
            state: &recorder,
        };
        match auto::decide(&facts, &mut st.memory) {
            Act::Start => "start",
            Act::Stop => "stop",
            Act::None => return,
        }
    };
    // a panic in the command counts as a failure, and must not end the watcher
    let error = match catch_unwind(AssertUnwindSafe(|| run(&[verb]))) {
        Ok(Ok(out)) if out.ok => None,
        Ok(Ok(out)) if !out.err.trim().is_empty() => Some(out.err.trim().to_string()),
        _ => Some(format!("Automatic {verb} failed.")),
    };
    if let Some(e) = &error {
        eprintln!("ozen app: {e}");
    }
    lock(state).error = error;
}

/// The meeting app that holds the mic, from `ozen mic` ({"app": name or null}). A failed command means none.
fn meeting_app(run: &impl Fn(&[&str]) -> io::Result<Out>) -> Option<String> {
    let out = run(&["mic"]).ok().filter(|o| o.ok)?;
    let v: Value = serde_json::from_str(&out.out).ok()?;
    v["app"].as_str().map(String::from)
}

/// `POST /api/mode` with {"mode": "always" | "meetings"}: saves it, forgets the last decision so the new mode applies
/// at once, and wakes the watcher. Anything else is refused and changes nothing.
pub fn set(body: &[u8], panel: &Panel) -> Reply {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let mode = match v["mode"].as_str() {
        Some(m @ ("always" | "meetings")) => m,
        _ => return refuse(400, &error::App::BadMode),
    };
    if let Err(e) = save(mode) {
        eprintln!("ozen app: {FILE}: {e}");
        return refuse(500, &error::App::ModeFile);
    }
    lock(&panel.auto).memory.last_wanted = None;
    let _ = panel.wake.send(());
    (
        200,
        "application/json",
        json!({"ok": true, "message": ""}).to_string().into_bytes(),
    )
}

/// Written through a temp file, so a crash leaves the old mode or the new one, never part of one.
fn save(mode: &str) -> io::Result<()> {
    let temp = format!("{FILE}.tmp");
    fs::write(&temp, mode)?;
    fs::rename(temp, FILE)
}

/// A panel command worked: the kept automatic error no longer applies.
pub fn clear_error(state: &Mutex<State>) {
    lock(state).error = None;
}

/// The "auto" part of /api/state: the mode, the meeting app while one holds the mic, and the kept error.
pub fn status(panel: &Panel) -> Value {
    let st = lock(&panel.auto);
    let meeting = auto::in_meeting(&st.memory, now())
        .then(|| st.memory.meeting_name.clone())
        .flatten();
    json!({"mode": saved(), "meeting": meeting, "error": st.error})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn done(out: &str) -> io::Result<Out> {
        Ok(Out {
            ok: true,
            out: out.into(),
            err: String::new(),
        })
    }

    /// A fake `ozen`: `status` is the recorder's state, `mic` the meeting app on the mic, and `start_err` makes
    /// `start` fail with that stderr. Every command it runs goes to `log`.
    fn fake<'a>(
        log: &'a RefCell<Vec<String>>,
        status: &'a str,
        mic: Option<&'a str>,
        start_err: Option<&'a str>,
    ) -> impl Fn(&[&str]) -> io::Result<Out> + 'a {
        move |args: &[&str]| {
            log.borrow_mut().push(args[0].to_string());
            match args[0] {
                "status" => done(status),
                "mic" => done(&json!({ "app": mic }).to_string()),
                "start" => match start_err {
                    Some(err) => Ok(Out {
                        ok: false,
                        out: String::new(),
                        err: err.into(),
                    }),
                    None => done(""),
                },
                _ => done(""),
            }
        }
    }

    fn ran(log: &RefCell<Vec<String>>) -> String {
        log.borrow().join(" ")
    }

    #[test]
    fn meetings_starts_on_a_meeting_and_stops_after_the_grace() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        tick(
            &st,
            "meetings",
            1000.0,
            100.0,
            true,
            fake(&log, "stopped", Some("Zoom"), None),
        );
        assert_eq!(ran(&log), "status mic start");
        log.borrow_mut().clear();
        // the mic drops for a moment: still the same meeting, nothing to do
        tick(
            &st,
            "meetings",
            1010.0,
            110.0,
            true,
            fake(&log, "recording", None, None),
        );
        assert_eq!(ran(&log), "status mic");
        log.borrow_mut().clear();
        let after = 1000.0 + crate::auto::MEETING_GRACE + 1.0;
        tick(
            &st,
            "meetings",
            after,
            130.0,
            true,
            fake(&log, "recording", None, None),
        );
        assert_eq!(ran(&log), "status mic stop");
    }

    #[test]
    fn the_first_decision_never_stops_a_recording() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        tick(
            &st,
            "meetings",
            1000.0,
            100.0,
            true,
            fake(&log, "recording", None, None),
        );
        assert_eq!(ran(&log), "status mic");
        assert!(lock(&st).memory.adopted);
    }

    #[test]
    fn a_manual_stop_sticks_while_the_meeting_goes_on() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        tick(
            &st,
            "meetings",
            1000.0,
            100.0,
            true,
            fake(&log, "recording", Some("Zoom"), None),
        );
        log.borrow_mut().clear();
        // the user pressed Stop: the meeting still holds the mic, and nothing starts again
        tick(
            &st,
            "meetings",
            1002.0,
            102.0,
            true,
            fake(&log, "stopped", Some("Zoom"), None),
        );
        assert_eq!(ran(&log), "status mic");
    }

    #[test]
    fn a_failed_start_is_kept_until_a_command_works() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        let fail = fake(&log, "stopped", Some("Zoom"), Some("no microphone"));
        tick(&st, "meetings", 1000.0, 100.0, true, fail);
        assert_eq!(lock(&st).error.as_deref(), Some("no microphone"));
        // the meeting ends: the stop works and clears the error
        tick(
            &st,
            "meetings",
            1100.0,
            200.0,
            true,
            fake(&log, "recording", None, None),
        );
        assert_eq!(lock(&st).error, None);
    }

    #[test]
    fn a_failure_without_a_message_says_so_even_when_it_panics() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        tick(
            &st,
            "meetings",
            1000.0,
            100.0,
            true,
            fake(&log, "stopped", Some("Zoom"), Some("")),
        );
        assert_eq!(lock(&st).error.as_deref(), Some("Automatic start failed."));
        let panics = |args: &[&str]| -> io::Result<Out> {
            match args[0] {
                "start" => panic!("boom"),
                "mic" => done(r#"{"app":"Teams"}"#),
                _ => done("stopped"),
            }
        };
        let st = Mutex::new(State::default());
        tick(&st, "meetings", 1000.0, 100.0, true, panics);
        assert_eq!(lock(&st).error.as_deref(), Some("Automatic start failed."));
    }

    #[test]
    fn a_failed_status_does_nothing() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        let broken = |args: &[&str]| -> io::Result<Out> {
            log.borrow_mut().push(args[0].to_string());
            Ok(Out {
                ok: false,
                out: String::new(),
                err: "no recorder".into(),
            })
        };
        tick(&st, "meetings", 1000.0, 100.0, true, broken);
        assert_eq!(ran(&log), "status");
        assert_eq!(lock(&st).error, None);
        assert_eq!(lock(&st).memory, Memory::default());
    }

    #[test]
    fn the_mic_is_asked_only_when_watched() {
        let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
        tick(
            &st,
            "meetings",
            1000.0,
            100.0,
            false,
            fake(&log, "stopped", Some("Zoom"), None),
        );
        assert_eq!(ran(&log), "status");
    }
}
