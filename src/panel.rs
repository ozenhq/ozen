//! What the menu bar panel shows, decided here so it's tested with the rest of ozen: the tag menu for a line
//! (`ozen tag-menu`, src/tag_menu.rs), the lines Review asks about (`ozen unsure`), the control buttons (`ozen controls`) and the
//! transcript itself with its timeline and footer (`ozen transcript`).
//! The menu bar app (src/bin/bar) only draws these.
use crate::error::{BadRows, ReadAsEmpty, Unshown};
use crate::fixes::read;
use crate::ignore::is_ignored;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io;

type Row = Map<String, Value>;

pub(crate) const LINES: &str = "lines.jsonl";
const TAGS: &str = "tags.json";
const LABELS: &str = "labels.json";
const STATS: &str = "stats.json";
const JUNK: &str = "junk.json";
const UNSURE: f64 = 0.08; // src/train.rs UNSURE: this close to the threshold, or to a second person
const REVIEW_AGE: f64 = 600.0; // after 10 minutes nobody remembers who said what
const SHOWN: usize = 400; // transcript lines in the panel
const HISTORY: usize = 5000; // lines.jsonl rows the timeline spans

/// Every transcript line the panel shows: all of lines.jsonl (notes too) but the old echoes in junk.json. A file
/// that cannot be read is logged and read as empty (`transcript_json` reports it).
pub(crate) fn rows() -> Vec<Row> {
    let junk: BTreeSet<String> = crate::crdt::lenient(JUNK, crate::crdt::try_read_json(JUNK));
    let all = crate::crdt::lenient(LINES, crate::crdt::try_read_rows(LINES)).rows;
    visible(all, &junk)
}

/// The rows the panel shows: live, with an id, and not in `junk`.
fn visible(all: Vec<Row>, junk: &BTreeSet<String>) -> Vec<Row> {
    all.into_iter()
        .filter(|r| {
            crate::crdt::is_live(r)
                && r.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !junk.contains(id))
        })
        .collect()
}

pub(crate) fn str_of<'a>(r: &'a Row, k: &str) -> &'a str {
    r.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Untagged lines ozen isn't sure who said, most uncertain first: the last retrain's verdict once there is one,
/// before that the transcriber's own doubt (same formula), so new lines reach Review without waiting for a tag.
/// Each says when it leaves Review (`until`).
fn unsure(rows: &[Row], tags: &Row, labels: &Row, threshold: Option<f64>) -> Vec<Value> {
    let mut out: Vec<(f64, Value)> = rows
        .iter()
        .filter_map(|r| {
            let id = str_of(r, "id");
            if tags
                .get(id)
                .and_then(Value::as_str)
                .is_some_and(|n| !n.is_empty())
            {
                return None;
            }
            let by = match labels.get(id) {
                None => r
                    .get("doubt")
                    .and_then(Value::as_f64)
                    .filter(|d| *d < UNSURE)?,
                Some(g) if g["unsure"] != true => return None,
                Some(g) => match (g["sim"].as_f64(), threshold) {
                    (Some(sim), Some(thr)) => {
                        (sim - thr).abs().min(g["margin"].as_f64().unwrap_or(0.0))
                    }
                    _ => 0.0,
                },
            };
            let t = r.get("t").and_then(Value::as_f64)?;
            let by = (by * 1000.0).round() / 1000.0;
            Some((by, json!({"id": id, "by": by, "until": t + REVIEW_AGE})))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|(_, v)| v).collect()
}

/// The panel's buttons for recorder `state`, with transcription off (split: record now, transcribe later) or on,
/// and `queued` chunks not yet transcribed.
fn controls(state: &str, split: bool, queued: usize) -> Value {
    json!({
        "start": {
            "title": if state == "paused" { "Resume" } else { "Start" },
            "enabled": matches!(state, "stopped" | "paused" | "processing"),
        },
        // a recording without a transcriber has nothing to keep loaded: Stop is the same
        "pause": {"enabled": state == "recording", "hidden": split},
        "stop": {"enabled": matches!(state, "recording" | "paused")},
        "queued": queued,
    })
}

/// `ozen tag-menu ID | unsure | transcript [PENDING] | controls STATE [split]`: the panel's JSON.
pub fn cli(usage: &str) {
    let arg = |i| std::env::args().nth(i);
    let out = match arg(1).as_deref().unwrap_or("") {
        "tag-menu" => match arg(2) {
            Some(id) => crate::tag_menu::json(&id),
            None => {
                println!("{usage}");
                std::process::exit(2);
            }
        },
        "unsure" => unsure_json(),
        "transcript" => transcript_json(&arg(2).unwrap_or_default()),
        _ => controls_json(
            &arg(2).unwrap_or_default(),
            arg(3).as_deref() == Some("split"),
        ),
    };
    println!("{out}");
}

pub fn unsure_json() -> Value {
    let threshold = read(STATS).get("threshold").and_then(Value::as_f64);
    json!(unsure(
        &rows(),
        &crate::crdt::read_map(TAGS),
        &read(LABELS),
        threshold
    ))
}

pub fn controls_json(state: &str, split: bool) -> Value {
    let queued = fs::read_dir("chunks").map_or(0, |d| {
        d.flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".wav"))
            .count()
    });
    controls(state, split, queued)
}

/// The transcript as the panel shows it, from the last HISTORY rows of lines.jsonl (`raw`, file order):
/// speakers corrected by tags (and a guess from the last retrain), text by fixes, the unsure ones marked.
/// `pending` holds what the panel just set and `ozen tag` / `ozen fix` haven't written yet:
/// {"tags": {id: name}, "fixes": {id: text}}. Returns {"lines" (the last SHOWN), "segments" (timeline bars of the latest
/// meeting, ignored voices left out), "review" (unsure lines that are shown: id, until), "footer"}.
fn transcript<'a>(
    raw: &'a [Row],
    junk: &BTreeSet<String>,
    tags: &'a Row,
    labels: &'a Row,
    fixes: &'a Row,
    unsure: &[Value],
    stats: &Row,
) -> Value {
    let mut lines: Vec<&Row> = raw
        .iter()
        .filter(|r| {
            r.get("t").and_then(Value::as_f64).is_some()
                && r.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !junk.contains(id))
        })
        .collect();
    lines.sort_by(|a, b| {
        a["t"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&b["t"].as_f64().unwrap_or(0.0))
    }); // stable, like Swift's
    let unsure_ids: BTreeSet<&str> = unsure.iter().filter_map(|u| u["id"].as_str()).collect();
    let view = |r: &'a Row| speaker_of(r, tags, labels, &unsure_ids);
    // The timeline shows one meeting, the latest: the lines after the last silence that ends a meeting.
    let start = lines
        .windows(2)
        .rposition(|w| {
            w[1]["t"].as_f64().unwrap_or(0.0) - w[0]["t"].as_f64().unwrap_or(0.0)
                > crate::meetings::GAP
        })
        .map_or(0, |i| i + 1);
    let segments: Vec<Value> = lines[start..]
        .iter()
        .filter_map(|r| {
            let (id, _, speaker, unsure) = view(r);
            let heard = str_of(r, "text");
            let text = fixes.get(id).and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or(heard);
            // older lines carry no duration: estimate it from the text's length
            let d = r.get("d").and_then(Value::as_f64).unwrap_or_else(|| (heard.chars().count() as f64 / 14.0).clamp(1.0, 15.0));
            (!is_ignored(speaker)).then(|| json!({"id": id, "t": r["t"], "d": d, "speaker": speaker, "text": text, "unsure": unsure}))
        })
        .collect();
    let today = chrono::Local::now().date_naive();
    let shown: Vec<Value> = lines[lines.len().saturating_sub(SHOWN)..]
        .iter()
        .map(|r| {
            let (id, tagged, speaker, unsure) = view(r);
            let heard = str_of(r, "text");
            let said = fixes.get(id).and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or(heard);
            let at = local(r["t"].as_f64().unwrap_or(0.0));
            let (time, day) = (at.format("%H:%M:%S").to_string(), day_label(at.date_naive(), today));
            json!({"id": id, "time": time, "day": day, "speaker": speaker, "mark": if tagged { "✓" } else if unsure { "?" } else { "" },
                   "src": str_of(r, "src"), "text": said, "heard": heard, "ignored": is_ignored(speaker), "unsure": unsure,
                   "rtl": said.chars().any(|c| ('\u{0590}'..='\u{05FF}').contains(&c))})
        })
        .collect();
    let shown_ids: BTreeSet<&str> = shown.iter().filter_map(|l| l["id"].as_str()).collect();
    let review: Vec<Value> = unsure
        .iter()
        .filter(|u| u["id"].as_str().is_some_and(|id| shown_ids.contains(id)))
        .map(|u| json!({"id": u["id"], "until": u["until"]}))
        .collect();
    let pct = |x: f64| format!("{}%", (x * 100.0).round() as i64);
    let mut acc = match stats.get("accuracy").and_then(Value::as_f64) {
        Some(a) => format!(
            "accuracy {} on {} checks",
            pct(a),
            stats.get("evaluated").cloned().unwrap_or(json!(0))
        ),
        None => "accuracy after 2 tags of one person".into(),
    };
    if let (Some(first), Some(now)) = (
        stats.get("accuracy_first").and_then(Value::as_f64),
        stats.get("accuracy").and_then(Value::as_f64),
    ) && first != now
    {
        acc += &format!(" (started at {})", pct(first)); // the first retrain's, not the last one's
    }
    let tagged = stats.get("tagged").and_then(Value::as_i64).unwrap_or(0);
    let ignored = match stats.get("ignored").and_then(Value::as_i64) {
        Some(n) if n > 0 => format!(" · {n} ignored"),
        _ => String::new(),
    };
    json!({"lines": shown, "segments": segments, "review": review,
           "footer": format!("  {acc} · {tagged} tagged{ignored} · orange ? = unsure, tag it to teach ozen · click text to fix it")})
}

/// (id, tagged, speaker, unsure): the speaker by tag, else the last retrain's guess, else the transcriber's.
fn speaker_of<'a>(
    r: &'a Row,
    tags: &'a Row,
    labels: &'a Row,
    unsure: &BTreeSet<&str>,
) -> (&'a str, bool, &'a str, bool) {
    let id = str_of(r, "id");
    let tag = tags
        .get(id)
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty());
    let speaker = tag
        .or_else(|| labels.get(id).and_then(|g| g["spk"].as_str()))
        .unwrap_or_else(|| r.get("spk").and_then(Value::as_str).unwrap_or("?"));
    (
        id,
        tag.is_some(),
        speaker,
        tag.is_none() && unsure.contains(id),
    )
}

/// The transcript's day line: "Today", "Yesterday", else "Mon 05 Oct".
fn day_label(day: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => day.format("%a %d %b").to_string(),
    }
}

fn local(t: f64) -> chrono::DateTime<chrono::Local> {
    chrono::DateTime::from_timestamp(t as i64, 0)
        .unwrap_or_default()
        .with_timezone(&chrono::Local)
}

/// Reads `r` for the panel: a file that cannot be read is named in `errors` (and logged once) and reads as empty.
fn or_empty<T: Default>(errors: &mut Vec<String>, file: &'static str, r: io::Result<T>) -> T {
    r.unwrap_or_else(|e| {
        crate::crdt::log_once(ReadAsEmpty(file, e).to_string());
        errors.push(Unshown(file).to_string());
        T::default()
    })
}

/// `file` with the panel's `pending` values for `key` ("tags" or "fixes") laid over it.
fn with_pending(file: &Row, pending: &Row, key: &str) -> Row {
    let mut m = file.clone();
    if let Some(p) = pending.get(key).and_then(Value::as_object) {
        m.extend(p.clone());
    }
    m
}

/// `ozen transcript [PENDING]`: see `transcript`. `errors` names each file that cannot be read and each row that
/// is left out. `unreadable` says that lines.jsonl could not be read whole.
/// The first error and the count of the others go to `footer`, which the menu bar shows.
pub fn transcript_json(pending: &str) -> Value {
    let pending: Row = serde_json::from_str(pending).unwrap_or_default();
    let mut errors = vec![];
    let tags_file: Row = or_empty(&mut errors, TAGS, crate::crdt::try_read_map(TAGS));
    let fixes_file: Row = or_empty(
        &mut errors,
        "fixes.json",
        crate::crdt::try_read_map("fixes.json"),
    );
    let read = crate::crdt::try_read_rows(LINES);
    let unreadable = read.as_ref().map_or(true, |f| !f.bad.is_empty());
    let file = or_empty(&mut errors, LINES, read);
    if !file.bad.is_empty() {
        errors.push(BadRows(LINES, &file.bad).to_string());
    }
    let junk: BTreeSet<String> = or_empty(&mut errors, JUNK, crate::crdt::try_read_json(JUNK));
    let stats: Row = or_empty(&mut errors, STATS, crate::crdt::try_read_json(STATS));
    let labels: Row = or_empty(&mut errors, LABELS, crate::crdt::try_read_json(LABELS));
    let (tags, fixes) = (
        with_pending(&tags_file, &pending, "tags"),
        with_pending(&fixes_file, &pending, "fixes"),
    );
    let all = file.rows;
    let raw: Vec<Row> = all[all.len().saturating_sub(HISTORY)..]
        .iter()
        .filter(|r| crate::crdt::is_live(r))
        .cloned()
        .collect();
    let shown = visible(all, &junk);
    let threshold = stats.get("threshold").and_then(Value::as_f64);
    // Review leaves out lines the panel just tagged (unsure() only knows the written tags)
    let unsure: Vec<Value> = unsure(&shown, &tags_file, &labels, threshold)
        .into_iter()
        .filter(|u| {
            u["id"].as_str().is_some_and(|id| {
                !pending
                    .get("tags")
                    .and_then(|t| t.get(id))
                    .and_then(Value::as_str)
                    .is_some_and(|n| !n.is_empty())
            })
        })
        .collect();
    let mut v = transcript(&raw, &junk, &tags, &labels, &fixes, &unsure, &stats);
    // a big exchange with another Mac shows its progress instead, until it's done (OFE-78)
    let progress = crate::sync::progress::read_at(crate::sync::status::now());
    let progress = progress.as_ref().and_then(crate::sync::progress::line);
    // the first error stays in the footer, also while the progress shows
    let first = errors.first().map(|e| match errors.len() {
        1 => format!("{e} (◕‿◕)"),
        n => format!("{e} (and {} more) (◕‿◕)", n - 1),
    });
    let footer: Vec<String> = first.into_iter().chain(progress).collect();
    if !footer.is_empty() {
        v["footer"] = json!(format!("  {}", footer.join(" · ")));
    }
    // the transcript itself is missing or partial: an empty list is then not "No transcript yet"
    v["unreadable"] = json!(unreadable);
    v["errors"] = json!(errors);
    v
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
