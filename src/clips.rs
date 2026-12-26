//! The audio of lines ozen isn't sure who said, so you can hear one before tagging it (`ozen play <line-id>`, the
//! tag menu's Play). The transcriber keeps each such line's span as a small AAC clip in clips/ (~14 MB per hour of
//! speech, local only, last `DAYS`); recent/ only holds the last few chunks, gone long before you get to tag.
//! Any other line still plays while its chunk is in recent/ or fixes/.
use crate::overlap::SR;
use crate::voices::anon;
use serde_json::{Map, Value};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Why a line has no audio to send. The web panel shows `NoClip` and sends the rest as a fixed sentence.
#[derive(Debug)]
pub enum ClipError {
    /// No clip is kept for the line: a note, or a line too old for its chunk. The sentence is the CLI's.
    NoClip(String),
    /// The line is not in lines.jsonl (the id).
    NoLine(String),
    /// lines.jsonl or the clip could not be read: the cause.
    Read(String),
    /// ffmpeg, or the file it writes, failed: the cause.
    Ffmpeg(String),
}

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoClip(why) | Self::Ffmpeg(why) => f.write_str(why),
            Self::NoLine(id) => write!(f, "no line {id}"),
            Self::Read(why) => write!(f, "could not read: {why}"),
        }
    }
}

impl std::error::Error for ClipError {}

const CLIPS: &str = "clips";
const DAYS: u64 = 7; // clips kept; past a week a line is rarely tagged by ear
const PAD: f64 = 0.2; // seconds of context around a line, so its first and last words aren't clipped
const BITRATE: &str = "32k"; // speech stays clear at an eighth of 16-bit 16 kHz WAV
const PLAYER: &str = "afplay"; // macOS's own; `ozen play` stops the one it started before
const DOUBT: f64 = 0.16; // twice Review's cutoff (src/panel.rs UNSURE): a retrain can move the threshold
const TRIM_EVERY: Duration = Duration::from_secs(3600); // old clips go while recording for days

fn clip(id: &str) -> PathBuf {
    Path::new(CLIPS).join(format!("{id}.m4a"))
}

/// Chunk file of a line id "<ms>-<source>-<n>", and the time it starts at.
pub(crate) fn chunk_of(id: &str) -> Option<(String, f64)> {
    let mut p = id.splitn(3, '-');
    let (ms, src) = (p.next()?, p.next()?);
    Some((format!("{ms}-{src}.wav"), ms.parse::<f64>().ok()? / 1000.0))
}

/// The whole chunk a line came from, while recent/ (or fixes/, for a fixed line) still has it.
fn chunk_file(id: &str) -> Option<PathBuf> {
    let (chunk, _) = chunk_of(id)?;
    ["recent", "fixes"]
        .iter()
        .map(|d| Path::new(d).join(&chunk))
        .find(|p| p.exists())
}

/// Line `id` has audio to play.
pub fn playable(id: &str) -> bool {
    clip(id).exists() || chunk_file(id).is_some()
}

/// AAC from ffmpeg: `input` args, then the clip, written whole or not at all.
fn encode(input: &[&str], pcm: Option<&[f32]>, out: &Path) -> Result<(), String> {
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = out.with_extension("part.m4a");
    let mut c = crate::cmd("ffmpeg")
        .args(["-nostdin", "-y", "-loglevel", "error"])
        .args(input)
        .args(["-ac", "1", "-c:a", "aac", "-b:a", BITRATE])
        .arg(&tmp)
        .stdin(if pcm.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    if let (Some(pcm), Some(mut stdin)) = (pcm, c.stdin.take()) {
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        stdin
            .write_all(&bytes)
            .map_err(|e| format!("ffmpeg: {e}"))?;
    } // stdin dropped: ffmpeg sees the end
    let o = c.wait_with_output().map_err(|e| format!("ffmpeg: {e}"))?;
    if !o.status.success() {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "ffmpeg: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    fs::rename(&tmp, out).map_err(|e| e.to_string())
}

/// Keeps the audio of a line the transcriber just wrote (`rec`, seconds `start`..`end` of its chunk's 16 kHz mono
/// `audio`) when you may want to hear it before saying who it was: an unnamed or unknown speaker, or a doubtful one.
pub fn keep_unsure(rec: &Value, audio: &[f32], start: f64, end: f64) {
    let spk = rec["spk"].as_str().unwrap_or("?");
    if !(anon(spk) || spk == "?" || rec["doubt"].as_f64().is_some_and(|d| d < DOUBT)) {
        return;
    }
    let id = rec["id"].as_str().unwrap_or_default();
    if let Err(e) = keep_at(&clip(id), audio, start, end) {
        eprintln!("no clip for {id}: {e}"); // optional: the line itself is what matters
    }
}

fn keep_at(out: &Path, audio: &[f32], start: f64, end: f64) -> Result<(), String> {
    let at = |s: f64| ((s * SR as f64).max(0.0) as usize).min(audio.len());
    let span = &audio[at(start - PAD)..at(end + PAD)];
    if span.is_empty() {
        return Ok(());
    }
    let rate = SR.to_string();
    encode(
        &["-f", "f32le", "-ar", &rate, "-ac", "1", "-i", "-"],
        Some(span),
        out,
    )
}

/// Drops clips older than `DAYS`, at most once per `TRIM_EVERY`.
pub fn trim() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if last.is_some_and(|t| t.elapsed() < TRIM_EVERY) {
        return;
    }
    *last = Some(Instant::now());
    let old = SystemTime::now() - Duration::from_secs(DAYS * 86400);
    for f in fs::read_dir(CLIPS).into_iter().flatten().flatten() {
        if f.metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|m| m < old)
        {
            let _ = fs::remove_file(f.path());
        }
    }
}

/// The clip of `line` (a lines.jsonl row), cut from its chunk first when only the chunk is left.
fn clip_for(line: &Map<String, Value>) -> Result<PathBuf, ClipError> {
    let id = line.get("id").and_then(Value::as_str).unwrap_or_default();
    let out = clip(id);
    if out.exists() {
        return Ok(out);
    }
    if line.get("src").and_then(Value::as_str) == Some("note") {
        return Err(ClipError::NoClip(format!(
            "{id} is a note: it has no audio"
        )));
    }
    let (Some(file), Some((_, t0)), Some(t), Some(d)) = (
        chunk_file(id),
        chunk_of(id),
        line.get("t").and_then(Value::as_f64),
        line.get("d").and_then(Value::as_f64),
    ) else {
        return Err(ClipError::NoClip(format!(
            "no audio kept for {id}: ozen keeps it {DAYS} days for lines it isn't sure about, and a few minutes for the rest"
        )));
    };
    let (from, len) = ((t - t0 - PAD).max(0.0), d + 2.0 * PAD);
    let file = file.to_string_lossy().to_string();
    let (from, len) = (format!("{from:.2}"), format!("{len:.2}"));
    encode(&["-ss", &from, "-t", &len, "-i", &file], None, &out).map_err(ClipError::Ffmpeg)?;
    Ok(out)
}

/// The audio of line `id` (a lines.jsonl row): its clip, or a clip cut from its chunk.
pub fn clip_of(id: &str) -> Result<PathBuf, ClipError> {
    let text = match fs::read_to_string(crate::panel::LINES) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(ClipError::Read(e.to_string())),
    };
    let raw = crate::crdt::parse_jsonl(&text);
    let line = crate::crdt::live_rows(&raw)
        .into_iter()
        .find(|r| r.get("id").and_then(Value::as_str) == Some(id))
        .ok_or_else(|| ClipError::NoLine(id.into()))?;
    clip_for(&line)
}

/// `ozen play <line-id> | stop`.
pub fn cli(usage: &str) {
    let done = match std::env::args().nth(2).as_deref() {
        Some("stop") => {
            stop();
            Ok(())
        }
        Some(id) => play(id),
        None => Err(usage.to_string()),
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// Plays the line in the background, stopping whatever `ozen play` started before.
pub fn play(id: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err(crate::error::Unsupported("playing a clip").into());
    }
    let path = clip_of(id).map_err(|e| e.to_string())?;
    stop();
    // outlives this command, so the panel never waits for the clip to end
    std::process::Command::new(PLAYER)
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{PLAYER}: {e}"))?;
    Ok(())
}

/// Stops a clip `ozen play` is playing in this checkout.
pub fn stop() {
    crate::procs::signal(crate::procs::Signal::Term, &format!("^{PLAYER} {CLIPS}/"));
}

#[cfg(test)]
#[path = "clips_tests.rs"]
mod tests;
