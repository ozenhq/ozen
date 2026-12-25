//! Who is on each source in the meeting happening now, so a call with one person per source needs no tagging.
//!
//! `ozen cast room Dana` tags every untagged room line of the live meeting as Dana, and the transcriber tags each
//! new room line the same way (call likewise). Voiceprint guesses are often wrong on a call, but the source isn't:
//! the room mic and the call audio are separate streams. The cast ends with the meeting: once nothing new is heard
//! for meetings::GAP and no audio is waiting, the transcriber clears it. `ozen cast room` clears it by hand.
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const CAST: &str = "cast.json"; // {"room": {"name": "Dana", "from": 1797884610.43}, "call": {...}}
const SOURCES: [&str; 2] = ["room", "call"]; // a line's "src"

type Row = Map<String, Value>;

pub fn read() -> Row {
    crate::fixes::read(CAST)
}

/// Who the cast says spoke on `src` at time `t`.
pub fn who<'a>(cast: &'a Row, src: &str, t: f64) -> Option<&'a str> {
    let c = cast.get(src)?;
    let name = c["name"].as_str().filter(|n| !n.trim().is_empty())?;
    (t >= c["from"].as_f64()?).then_some(name)
}

/// Lines this Mac transcribed. Synced lines from other Macs carry their own `@device` id suffix: their
/// room mic is not this room's.
fn ours(id: &str) -> bool {
    id.ends_with(&format!("@{}", crate::crdt::device()))
}

/// The newest line this Mac heard, or 0 with none: a transcriber that starts now clears a cast whose
/// meeting already ended, instead of keeping it until GAP after the restart.
pub fn heard_at_start(rows: &[Row]) -> f64 {
    rows.iter()
        .filter(|r| r.get("id").and_then(Value::as_str).is_some_and(ours))
        .filter_map(|r| r.get("t")?.as_f64())
        .fold(0.0, f64::max)
}

/// (id, name) for each untagged line the cast names: your own tags, Ignored ones included, always win.
fn untagged(rows: &[Row], tags: &Row, cast: &Row) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?;
            if !ours(id) {
                return None;
            }
            if tags
                .get(id)
                .and_then(Value::as_str)
                .is_some_and(|n| !n.is_empty())
            {
                return None;
            }
            let name = who(cast, r.get("src")?.as_str()?, r.get("t")?.as_f64()?)?;
            Some((id.to_string(), name.to_string()))
        })
        .collect()
}

/// The ids the cast names, grouped by name: one tags.json write per name, not one per line.
fn named(lines: &[(String, f64)], src: &str, cast: &Row) -> BTreeMap<String, Vec<String>> {
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, t) in lines.iter().filter(|(id, _)| !id.is_empty()) {
        if let Some(name) = who(cast, src, *t) {
            by_name
                .entry(name.to_string())
                .or_default()
                .push(id.clone());
        }
    }
    by_name
}

/// Tags the lines one chunk wrote: `lines` are (id, t) from source `src`. One read of the cast and one
/// tags.json write per name. shortcut: read-modify-write without a lock, like every other tagger, so a
/// panel tag written in the same instant can be lost; upgrade with a lock in ignore::tag.
pub fn tag_chunk(lines: &[(String, f64)], src: &str) {
    for (name, ids) in named(lines, src, &read()) {
        if let Err(e) = crate::ignore::try_tag(&ids, &name) {
            eprintln!(
                "cast: could not tag {} lines as {name}: {e}. Free disk space and run ozen cast {src} {name} again.",
                ids.len()
            );
        }
    }
}

/// The transcriber calls this when it has no audio waiting: a meeting silent for GAP is over.
pub fn end_if_over(last_heard: f64, now: f64) {
    match clear_if_over(last_heard, now) {
        Ok(true) => println!("meeting over: cleared the cast"),
        Ok(false) => {}
        Err(e) => eprintln!(
            "cast: could not clear {CAST}: {e}. The cast stays set. Free disk space, then run ozen cast again."
        ),
    }
}

/// Clears the cast when its meeting is over. Ok(true) only when the file was removed. A cast set before the
/// meeting's first line counts its own `from` as heard, so it is not cleared as the previous meeting's end.
fn clear_if_over(last_heard: f64, now: f64) -> std::io::Result<bool> {
    if !std::fs::exists(CAST).unwrap_or(false) {
        return Ok(false);
    }
    let heard = read()
        .values()
        .filter_map(|c| c["from"].as_f64())
        .fold(last_heard, f64::max);
    if now - heard > crate::meetings::GAP {
        std::fs::remove_file(CAST)?;
        return Ok(true);
    }
    Ok(false)
}

/// Writes cast.json; a failed write is an error for the command, not a panic.
fn save(cast: &Row) -> Result<(), String> {
    let json = serde_json::to_string_pretty(&Value::Object(cast.clone())).expect("json") + "\n";
    crate::crdt::write_atomic(CAST, json.as_bytes())
        .map_err(|e| format!("could not save {CAST}: {e}. Nothing changed. Free disk space and run the command again."))
}

/// `ozen cast [SOURCE [NAME]]`: print the cast, clear a source, or name who is on it from the live meeting's start.
pub fn cli(args: &[String], now: f64) -> Result<(), String> {
    let mut cast = read();
    let Some(src) = args.first() else {
        println!("{}", Value::Object(cast));
        return Ok(());
    };
    if !SOURCES.contains(&src.as_str()) {
        return Err(format!("source must be one of {}", SOURCES.join(", ")));
    }
    match args.get(1).filter(|n| !n.trim().is_empty()) {
        None => {
            // A clear tags nothing: the lines the cast named are already tagged.
            cast.remove(src);
            save(&cast)?;
            println!("cleared {src}");
            return Ok(());
        }
        Some(name) => {
            // the meeting happening now, from its first line; none yet: from now on
            let from = crate::meetings::all()
                .last()
                .map(crate::meetings::Meeting::span)
                .filter(|(_, last)| now - last <= crate::meetings::GAP)
                .map_or(now, |(first, _)| first);
            cast.insert(
                src.clone(),
                json!({"name": name.trim(), "from": (from * 100.0).floor() / 100.0}),
            );
        }
    }
    save(&cast)?;
    let todo = untagged(
        &crate::fixes::lines(),
        &crate::crdt::read_map("tags.json"),
        &cast,
    );
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, name) in todo.iter().cloned() {
        by_name.entry(name).or_default().push(id);
    }
    for (name, ids) in &by_name {
        crate::ignore::try_tag(ids, name).map_err(|e| {
            format!(
                "could not tag {} lines as {name}: {e}. The cast is saved. Free disk space and run ozen cast {src} {name} again to finish.",
                ids.len()
            )
        })?;
    }
    println!("tagged {} lines", todo.len());
    Ok(())
}

#[cfg(test)]
#[path = "cast_tests.rs"]
mod tests;
