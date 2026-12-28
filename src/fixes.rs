//! Transcript fixes and what ozen learns from them, plus the transcript view that shows them.
//!
//! `ozen fix <line-id> "right text"` stores the fix in fixes.json (empty text clears it) and relearns
//! learned.json, which the transcriber reads live: words the fixes added go into Whisper's prompt so it
//! spells them right, and a correction made `LEARN.repeat` times is applied to new lines automatically.
//! Each fix also keeps its chunk audio (fixes/) with the right text, for fine-tuning a model later.
use crate::clips::chunk_of;
use crate::error::BadRead;
use regex::Regex;
use serde_json::{Map, Value, json};
use similar::{Algorithm, DiffTag, capture_diff_slices};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

const LINES: &str = "lines.jsonl";

#[path = "prints.rs"]
pub(crate) mod prints_cache;
pub(crate) use prints_cache::prints;
const FIXES: &str = "fixes.json";
const LEARNED: &str = "learned.json";
const FIX_AUDIO: &str = "fixes";
/// How fixes turn into what the transcriber uses. `ozen eval` sweeps these to find the best values.
#[derive(Clone, Copy, Debug)]
pub struct Learn {
    pub vocab: usize, // most learned hint words; Whisper's prompt is ~220 tokens, shared with the vocabulary and the previous line
    pub repeat: usize, // the same correction this many times becomes an automatic replacement (0: never)
}
pub const LEARN: Learn = Learn {
    vocab: 30,
    repeat: 2,
};

pub static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\w+(?:['"״׳]\w+)*"#).unwrap()); // ג'ירה, צה"ל stay whole

/// The JSON object at `path`, empty when it is missing or fails (logged once): for readers that only show data.
pub(crate) fn read(path: &str) -> Map<String, Value> {
    crate::crdt::lenient(path, crate::crdt::try_read_json(path))
}

/// Replaces the file whole (`write_atomic`): the transcriber reads learned.json while sync relearns.
pub(crate) fn write(path: &str, v: &Value) {
    let json = serde_json::to_string_pretty(v).expect("json") + "\n";
    crate::crdt::write_atomic(path, json.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
}

/// Transcript lines in file order (only lines with a voiceprint, like src/train.rs); an error when lines.jsonl
/// cannot be read.
pub(crate) fn try_lines() -> io::Result<Vec<Map<String, Value>>> {
    let rows = crate::crdt::try_read_rows(LINES)?.rows;
    Ok(rows
        .into_iter()
        .filter(|r| r.get("e").is_some_and(|e| !e.is_null()))
        .collect())
}

/// `try_lines`, with no lines when lines.jsonl cannot be read (logged once): for readers that only show data.
pub(crate) fn lines() -> Vec<Map<String, Value>> {
    crate::crdt::lenient(LINES, try_lines())
}

/// Whisper's own text, before automatic corrections (the transcriber keeps it as "heard" when they changed it).
fn heard(r: &Map<String, Value>) -> &str {
    r.get("heard")
        .and_then(Value::as_str)
        .unwrap_or(str_of(r, "text"))
}

fn str_of<'a>(r: &'a Map<String, Value>, k: &str) -> &'a str {
    r.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Count keeping first-seen order, so ties rank by which came first.
fn bump(counts: &mut Vec<(String, usize)>, key: String) {
    match counts.iter_mut().find(|(k, _)| *k == key) {
        Some((_, n)) => *n += 1,
        None => counts.push((key, 1)),
    }
}

/// What (heard, right) pairs teach: the words the fixes added, most used first, and each correction made
/// `cfg.repeat`+ times (the most common one, when a phrase was fixed different ways). A correction is
/// skipped while any fixed line still keeps the "wrong" phrase: there it was right, so replacing it is unsafe.
pub fn rules(pairs: &[(&str, &str)], cfg: Learn) -> Value {
    let (mut added, mut fixed) = (vec![], vec![]);
    for (heard, right) in pairs {
        let a: Vec<&str> = WORD.find_iter(heard).map(|m| m.as_str()).collect();
        let b: Vec<&str> = WORD.find_iter(right).map(|m| m.as_str()).collect();
        for op in capture_diff_slices(Algorithm::Myers, &a, &b) {
            let (tag, old, new) = op.as_tag_tuple();
            if matches!(tag, DiffTag::Replace | DiffTag::Insert) {
                for w in b[new.clone()].iter().filter(|w| w.chars().count() > 1) {
                    bump(&mut added, w.to_string());
                }
            }
            if tag == DiffTag::Replace {
                bump(
                    &mut fixed,
                    format!("{}\t{}", a[old].join(" "), b[new].join(" ")),
                );
            }
        }
    }
    added.sort_by_key(|x| std::cmp::Reverse(x.1)); // stable: ties keep first-seen order
    fixed.sort_by_key(|x| std::cmp::Reverse(x.1));
    let mut replace = Map::new();
    for (pair, _) in fixed
        .into_iter()
        .filter(|(_, n)| cfg.repeat > 0 && *n >= cfg.repeat)
    {
        let (wrong, right) = pair.split_once('\t').unwrap();
        let kept = pairs.iter().any(|(_, r)| {
            WORD.find_iter(r)
                .map(|m| m.as_str())
                .collect::<Vec<_>>()
                .windows(wrong.split(' ').count())
                .any(|w| w.join(" ") == wrong)
        });
        if !kept {
            replace.entry(wrong).or_insert(json!(right));
        }
    }
    let vocab: Vec<String> = added.into_iter().take(cfg.vocab).map(|(w, _)| w).collect();
    json!({"vocab": vocab, "replace": replace})
}

pub fn fix(id: &str, text: &str) -> Result<(), String> {
    let all = try_lines().map_err(|e| BadRead(LINES, e).to_string())?;
    let line = all
        .iter()
        .find(|r| str_of(r, "id") == id)
        .ok_or(format!("no line {id}"))?;
    let mut fixes = crate::crdt::try_read_map(FIXES).map_err(|e| BadRead(FIXES, e).to_string())?;
    if !text.is_empty() && text != str_of(line, "text") {
        fixes.insert(id.into(), json!(text));
        // recent/ rotates: keep the audio while it's still there
        if let Some((chunk, _)) = chunk_of(id)
            && Path::new("recent").join(&chunk).exists()
        {
            fs::create_dir_all(FIX_AUDIO).map_err(|e| e.to_string())?;
            fs::copy(
                Path::new("recent").join(&chunk),
                Path::new(FIX_AUDIO).join(&chunk),
            )
            .map_err(|e| e.to_string())?;
        }
    } else {
        fixes.remove(id);
    }
    crate::crdt::write_map(FIXES, &fixes)?;
    relearn()
}

/// Rebuild learned.json (and the fixes' audio dataset) from fixes.json; prints a summary. A file that cannot be
/// read stops it before anything is written.
pub fn relearn() -> Result<(), String> {
    let all = try_lines().map_err(|e| BadRead(LINES, e).to_string())?;
    let fixes = crate::crdt::try_read_map(FIXES).map_err(|e| BadRead(FIXES, e).to_string())?;
    let by_id = |s: &str| all.iter().find(|r| str_of(r, "id") == s);
    // Learn from what Whisper heard, before automatic corrections: undoing a wrong one then just cancels it.
    let pairs: Vec<(&str, &str)> = fixes
        .iter()
        .filter_map(|(s, t)| Some((heard(by_id(s)?), t.as_str()?)))
        .collect();
    let learned = rules(&pairs, LEARN);
    write(LEARNED, &learned);

    if Path::new(FIX_AUDIO).exists() {
        // the line's span inside its kept chunk, with the right text
        let rows: String = fixes
            .iter()
            .filter_map(|(s, t)| {
                let (chunk, start) = chunk_of(s)?;
                let r = by_id(s)?;
                let offset = r.get("t")?.as_f64()? - start;
                let row = json!({"audio": chunk, "start": (offset * 100.0).round() / 100.0,
                                 "duration": r.get("d"), "text": t});
                Path::new(FIX_AUDIO)
                    .join(&chunk)
                    .exists()
                    .then(|| row.to_string() + "\n")
            })
            .collect();
        fs::write(Path::new(FIX_AUDIO).join("dataset.jsonl"), rows).map_err(|e| e.to_string())?;
    }
    println!(
        "{}",
        json!({"fixes": fixes.len(), "vocab": learned["vocab"].as_array().map_or(0, Vec::len),
                          "replace": learned["replace"]})
    );
    Ok(())
}

/// Last n lines, time-ordered, with tagged/relabeled speakers and fixed text.
pub fn show(n: usize) {
    let (tags, labels, fixes) = (
        crate::crdt::read_map("tags.json"),
        read("labels.json"),
        crate::crdt::read_map(FIXES),
    );
    let mut all = lines();
    all.sort_by(|a, b| {
        a["t"]
            .as_f64()
            .partial_cmp(&b["t"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let tz = jiff::tz::TimeZone::system();
    for r in &all[all.len().saturating_sub(n)..] {
        let id = str_of(r, "id");
        let t = r["t"].as_f64().unwrap_or(0.0);
        let ts = jiff::Timestamp::from_millisecond((t * 1000.0) as i64)
            .map_or_default(|s| s.to_zoned(tz.clone()).strftime("%H:%M:%S").to_string());
        let tag = tags
            .get(id)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let label = labels.get(id);
        let guess = label.and_then(|l| l["spk"].as_str());
        let spk = tag.or(guess).unwrap_or(str_of(r, "spk"));
        let mark = if tag.is_some() {
            " ✓"
        } else if label.is_some_and(|l| l["unsure"] == true) {
            " ?"
        } else {
            ""
        };
        let text = fixes
            .get(id)
            .and_then(Value::as_str)
            .unwrap_or(str_of(r, "text"));
        println!("[{ts}] {spk}{mark} ({}): {text}", str_of(r, "src"));
    }
}

#[cfg(test)]
#[path = "fixes_tests.rs"]
mod tests;
