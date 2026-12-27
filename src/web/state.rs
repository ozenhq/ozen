//! The answer of `GET /api/state`: everything the page shows, read from the CLI and the panel's functions.
use super::{Panel, cli::read, log, mode};
use crate::{error, fixes, hearing, panel};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::thread;

/// Everything the page shows, read from the CLI and the panel's own functions (the same ones `ozen transcript` uses).
pub(super) fn state(panel: &Panel) -> io::Result<Value> {
    // two processes on every poll: run them side by side
    let (status, health) = thread::scope(|s| {
        let health = s.spawn(|| read(&["health"]));
        (read(&["status"]), health.join())
    });
    let status = status?;
    // a failed health check is a warning: the buttons, Stop above all, must keep working
    let health = health
        .map_err(|_| io::Error::other("the health check panicked"))
        .and_then(|h| h)
        .unwrap_or_else(|e| {
            log::warn(e);
            error::App::Command("health".into()).to_string()
        });
    let mut health: Vec<String> = health
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(String::from)
        .collect();
    // a data file that cannot be read is a warning too; its lines are not shown as an empty transcript
    let mut transcript = panel::transcript_json("");
    let errors = transcript["errors"].take();
    let unreadable = transcript["unreadable"].take();
    health.extend(
        errors
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(String::from)),
    );
    health.extend(mode::health(panel));
    let (shown, review) = lines(transcript);
    Ok(json!({
        "status": status,
        "controls": panel::controls_json(&status, false),
        "health": health,
        "unreadable": unreadable,
        "read_errors": errors,
        "lines": shown,
        "review": review,
        "models": hearing::menu(Path::new("")),
        "auto": mode::status(panel),
    }))
}

/// The ids of the lines `ozen fix` takes: those with a voiceprint. The page offers them and `/api/fix` accepts them.
pub(super) fn voiced() -> HashSet<String> {
    fixes::lines()
        .iter()
        .map(|r| panel::str_of(r, "id").to_string())
        .collect()
}

/// The transcript's lines, each with `fixable`, and the ids Review asks about now (most uncertain first): the
/// unsure lines whose `until` is not past yet. Both come from the caller's one `transcript_json` call.
fn lines(mut t: Value) -> (Value, Vec<String>) {
    let mut lines = t["lines"].take();
    let voiced = voiced();
    for line in lines.as_array_mut().into_iter().flatten() {
        line["fixable"] = json!(line["id"].as_str().is_some_and(|id| voiced.contains(id)));
    }
    let now = chrono::Utc::now().timestamp() as f64;
    let review = t["review"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|u| u["until"].as_f64().is_some_and(|until| until >= now))
        .filter_map(|u| u["id"].as_str().map(String::from))
        .collect();
    (lines, review)
}
