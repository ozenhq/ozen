//! Reads and writes of ozen's data files (issue #269). A missing file is empty. A file that exists but cannot be
//! read or parsed is an error: a reader never shows it as empty, and a writer never replaces it. Bad JSONL rows are
//! left out and logged once. The menu bar app compiles crdt.rs, and this file with it: import only `crate::error`.
use super::{Row, sorted, stamp, write_atomic};
use crate::error::{BadRead, ReadAsEmpty};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::sync::Mutex;

/// Logs `msg` to stderr the first time only: the readers run on every panel poll.
pub fn log_once(msg: String) {
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if SEEN.lock().is_ok_and(|mut seen| seen.insert(msg.clone())) {
        eprintln!("ozen: warn: {msg}");
    }
}

/// `r`, or empty when it failed: the failure is logged once. For a reader that only shows data; a writer
/// must not use it, or it would replace a file it could not read.
pub fn lenient<T: Default>(file: &str, r: io::Result<T>) -> T {
    r.unwrap_or_else(|e| {
        log_once(ReadAsEmpty(file, e).to_string());
        T::default()
    })
}

/// The JSON file at `path` as `T`: `T::default()` when missing, an error when unreadable or not a `T`.
pub fn try_read_json<T: DeserializeOwned + Default>(path: &str) -> io::Result<T> {
    match fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| io::Error::new(ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

/// The live values of the map file at `path` (see `live_map`).
pub fn try_read_map(path: &str) -> io::Result<Row> {
    try_read_json::<Row>(path).map(|raw| live_map(&raw))
}

/// `try_read_map`, empty when it fails (logged once). For a reader that only shows data.
pub fn read_map(path: &str) -> Row {
    lenient(path, try_read_map(path))
}

/// An entry's value: None for a tombstone. A non-object is a value written before entries existed.
fn value(e: &Value) -> Option<&Value> {
    match e {
        Value::Object(o) => o.get("val"),
        x => Some(x),
    }
}

/// The map's values, without tombstones: what readers want.
pub fn live_map(raw: &Row) -> Row {
    raw.iter()
        .filter_map(|(k, e)| Some((k.clone(), value(e)?.clone())))
        .collect()
}

/// The raw map after setting its live values to `live`: changed keys get a new version, dropped ones a tombstone.
pub fn edit_map(mut raw: Row, live: &Row) -> Row {
    let old = live_map(&raw);
    for (k, x) in live.iter().filter(|(k, x)| old.get(*k) != Some(*x)) {
        let v = stamp(raw.get(k));
        raw.insert(k.clone(), json!({"v": v, "val": x}));
    }
    for k in old.keys().filter(|k| !live.contains_key(*k)) {
        let v = stamp(raw.get(k));
        raw.insert(k.clone(), json!({"v": v}));
    }
    raw
}

/// Save `live` as the map file at `path` (see `edit_map`). An unreadable file is an error, and nothing is written.
pub fn write_map(path: &'static str, live: &Row) -> Result<(), String> {
    let raw = try_read_json::<Row>(path).map_err(|e| BadRead(path, e).to_string())?;
    let raw = edit_map(raw, live);
    write_atomic(
        path,
        (serde_json::to_string_pretty(&sorted(&Value::from(raw))).expect("json") + "\n").as_bytes(),
    )
}

/// lines.jsonl's rows, and the 1-based numbers of the lines that are not JSON objects (`bad`), and of an
/// unterminated last line that is not one (`partial`).
#[derive(Default)]
pub struct Jsonl {
    pub rows: Vec<Row>,
    pub bad: Vec<usize>,
    pub partial: Option<usize>,
}

/// The rows of JSONL `bytes` of `file` (for the log). Read line by line, so one bad line spoils no other. A
/// blank line is not bad. An unterminated last line is a row being written: read when whole, never counted.
pub fn rows_of(file: &str, bytes: &[u8]) -> Jsonl {
    let mut out = Jsonl::default();
    let whole = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    for (i, line) in bytes[..whole].split(|&b| b == b'\n').enumerate() {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Row>(line) {
            Ok(r) => out.rows.push(r),
            Err(_) => {
                log_once(format!("file={file} line={}: not a JSON object", i + 1));
                out.bad.push(i + 1);
            }
        }
    }
    let tail = &bytes[whole..];
    match serde_json::from_slice::<Row>(tail) {
        Ok(r) => out.rows.push(r),
        Err(_) if tail.iter().all(u8::is_ascii_whitespace) => {}
        Err(_) => out.partial = Some(bytes[..whole].iter().filter(|&&b| b == b'\n').count() + 1),
    }
    out
}

/// The rows of the JSONL file at `path`: empty when missing, an error when it cannot be read.
pub fn try_read_rows(path: &str) -> io::Result<Jsonl> {
    match fs::read(path) {
        Ok(b) => Ok(rows_of(path, &b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Jsonl::default()),
        Err(e) => Err(e),
    }
}
