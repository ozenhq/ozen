//! The record mode in the panel: Always (record until you stop) or Meetings (record while a meeting app uses the mic).
//! A thread decides every 2 s with the rules of src/bin/bar/auto.rs (included as `auto`), as the macOS app does, so a
//! manual Pause or Stop sticks. The mode is the file `record-mode` in the data folder.
use super::cli::{Out, ozen_run};
use super::{Panel, Reply, refuse};
use crate::auto::{self, Act, Facts, Memory};
use crate::error;
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(test)]
mod tests;

const FILE: &str = "record-mode";
const EVERY: Duration = Duration::from_secs(2);
const WARNING: &str = "Meetings mode records only on Windows: nothing starts by itself here. Pick Always, or press Start.";

/// What the watcher keeps. `check`: the last mode, status or mic check that failed (replaced on every tick, cleared when
/// they work). `failed`: the last automatic start or stop that failed (kept until the next good command or mode change).
#[derive(Default)]
pub struct State {
    pub memory: Memory,
    pub check: Option<error::App>,
    pub failed: Option<error::App>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The saved mode: "meetings", or "always" when the file is missing or says anything else. Another read error is returned.
pub fn saved() -> io::Result<&'static str> {
    match fs::read_to_string(FILE) {
        Ok(text) if text.trim() == "meetings" => Ok("meetings"),
        Ok(_) => Ok("always"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok("always"),
        Err(e) => Err(e),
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

/// One decision. `mode` is the saved mode, `run` runs the `ozen` commands. With `watch_mic` (Windows), the mic
/// names the meeting app. Runs `start` or `stop` only when the decision flips. A failed check runs nothing and does
/// not touch the decision memory.
pub fn tick(
    state: &Mutex<State>,
    mode: io::Result<&str>,
    now: f64,
    since_launch: f64,
    watch_mic: bool,
    run: impl Fn(&[&str]) -> io::Result<Out>,
) {
    let (mode, recorder, mic_app) = match checks(mode, watch_mic, &run) {
        Ok(facts) => facts,
        Err(e) => {
            note(&mut lock(state).check, Some(e));
            return;
        }
    };
    // the lock is released before the command runs: a slow start must not hold up the panel's state
    let verb = {
        let mut st = lock(state);
        note(&mut st.check, None);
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
    let failed = match run(&[verb]) {
        Ok(out) if out.ok => None,
        Ok(out) => {
            let reason = out.reason();
            if reason.is_none() {
                print_crash(verb, &out);
            }
            Some(error::App::AutoCommand(verb, reason))
        }
        Err(e) => Some(error::App::AutoCommand(verb, Some(e.to_string()))),
    };
    note(&mut lock(state).failed, failed);
}

/// The three checks before a decision: the mode file, `ozen status`, and (on Windows) `ozen mic`.
fn checks<'a>(
    mode: io::Result<&'a str>,
    watch_mic: bool,
    run: &impl Fn(&[&str]) -> io::Result<Out>,
) -> Result<(&'a str, String, Option<String>), error::App> {
    let mode = mode.map_err(|e| error::App::ModeRead(Some(e.to_string())))?;
    let recorder = check("`ozen status`", run, "status")?;
    let mic_app = if watch_mic { meeting_app(run)? } else { None };
    Ok((mode, recorder, mic_app))
}

/// The stdout of a check command that must succeed. Otherwise the error names the command and its reason.
fn check(
    what: &'static str,
    run: &impl Fn(&[&str]) -> io::Result<Out>,
    arg: &str,
) -> Result<String, error::App> {
    match run(&[arg]) {
        Ok(out) if out.ok => Ok(out.out.trim().to_string()),
        Ok(out) => {
            let reason = out.reason();
            if reason.is_none() {
                print_crash(arg, &out);
            }
            Err(error::App::AutoCheck(what, reason))
        }
        Err(e) => Err(error::App::AutoCheck(what, Some(e.to_string()))),
    }
}

/// A failed command with no reason (it crashed): its full text goes to stderr, as `command` in web/mod.rs prints it.
fn print_crash(verb: &str, out: &Out) {
    let text = out.message();
    if !text.is_empty() {
        eprintln!("ozen app: ozen {verb}: {text}");
    }
}

/// The meeting app that holds the mic, from `ozen mic` ({"app": name or null}).
fn meeting_app(run: &impl Fn(&[&str]) -> io::Result<Out>) -> Result<Option<String>, error::App> {
    let out = check("`ozen mic`", run, "mic")?;
    let v: Value = serde_json::from_str(&out).map_err(|e| {
        error::App::AutoCheck("`ozen mic`", Some(format!("its answer is not JSON: {e}")))
    })?;
    Ok(v["app"].as_str().map(String::from))
}

/// Keeps `next` in `slot`. A new message goes to stderr once, not again on every tick.
fn note(slot: &mut Option<error::App>, next: Option<error::App>) {
    let before = slot.as_ref().map(ToString::to_string);
    if let Some(e) = next
        .as_ref()
        .filter(|e| before.as_deref() != Some(e.to_string().as_str()))
    {
        eprintln!("ozen app: {e}");
    }
    *slot = next;
}

/// `POST /api/mode` with {"mode": "always" | "meetings"}: saves it, forgets the last decision and any kept failure so the
/// new mode applies at once, and wakes the watcher. Anything else is refused and changes nothing.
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
    {
        let mut st = lock(&panel.auto);
        st.memory.last_wanted = None;
        st.failed = None;
    }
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

/// A panel command worked: the kept automatic failure no longer applies.
pub fn clear_error(state: &Mutex<State>) {
    lock(state).failed = None;
}

/// The "auto" part of /api/state: the mode (null when the file cannot be read), and the meeting app while one holds the mic.
pub fn status(panel: &Panel) -> Value {
    let st = lock(&panel.auto);
    let meeting = auto::in_meeting(&st.memory, now())
        .then(|| st.memory.meeting_name.clone())
        .flatten();
    json!({"mode": saved().ok(), "meeting": meeting})
}

/// The lines the panel's health list gets from recording by itself.
pub fn health(panel: &Panel) -> Vec<String> {
    let st = lock(&panel.auto);
    health_lines(&st, saved().ok(), cfg!(windows))
}

/// The current check error (else the kept failure), and on a platform that cannot record meetings, a warning for Meetings.
fn health_lines(st: &State, mode: Option<&str>, windows: bool) -> Vec<String> {
    let mut lines: Vec<String> = st
        .check
        .as_ref()
        .or(st.failed.as_ref())
        .map(ToString::to_string)
        .into_iter()
        .collect();
    if !windows && mode == Some("meetings") {
        lines.push(WARNING.into());
    }
    lines
}
