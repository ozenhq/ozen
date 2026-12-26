#![cfg(windows)]
//! `ozen record` on Windows with no audio device: the recorder starts, writes chunks, and `pause` stops it.
//! Nothing is transcribed: `record` starts no transcriber, so no models are needed.
use assert_cmd::Command;
use std::fs;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Runs `ozen` on the sample folder `dir` (OZEN_DIR, as the menu bar app does) and returns its stdout.
fn ozen(dir: &Path, args: &[&str]) -> String {
    let out = Command::cargo_bin("ozen")
        .unwrap()
        .env("OZEN_DIR", dir)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Polls `ok` every 200 ms until it holds or `within` has passed.
fn wait_for(within: Duration, mut ok: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < within {
        if ok() {
            return true;
        }
        sleep(Duration::from_millis(200));
    }
    false
}

fn wavs(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |d| {
        d.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "wav"))
            .count()
    })
}

/// Pauses the recorder when the test ends, however it ends.
struct Pause<'a>(&'a Path);

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        ozen(self.0, &["pause"]);
    }
}

#[test]
fn records_chunks_then_pauses() {
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("target/release");
    fs::create_dir_all(&release).unwrap();
    fs::copy(assert_cmd::cargo::cargo_bin("rec"), release.join("rec.exe")).unwrap();
    let _pause = Pause(dir.path());
    let chunks = dir.path().join("chunks");

    ozen(dir.path(), &["record"]);
    assert!(
        wait_for(Duration::from_secs(30), || ozen(dir.path(), &["status"])
            == "recording"),
        "the recorder never reported recording"
    );
    assert!(
        wait_for(Duration::from_secs(30), || wavs(&chunks.join(".partial"))
            > 0),
        "no chunk was started"
    );
    sleep(Duration::from_secs(3));

    ozen(dir.path(), &["pause"]);
    assert!(
        wait_for(Duration::from_secs(30), || ozen(dir.path(), &["status"])
            != "recording"),
        "the recorder did not stop"
    );
    assert!(wavs(&chunks) > 0, "no finished chunk in chunks/");
    assert_eq!(wavs(&chunks.join(".partial")), 0);
    assert!(!dir.path().join(".rec-stop").exists());
}

#[test]
fn record_then_stop_starts_no_transcriber() {
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("target/release");
    fs::create_dir_all(&release).unwrap();
    fs::copy(assert_cmd::cargo::cargo_bin("rec"), release.join("rec.exe")).unwrap();
    let _pause = Pause(dir.path());

    ozen(dir.path(), &["record"]);
    assert!(
        wait_for(Duration::from_secs(30), || ozen(dir.path(), &["status"])
            == "recording"),
        "the recorder never reported recording"
    );
    ozen(dir.path(), &["stop"]);
    assert_eq!(ozen(dir.path(), &["status"]), "stopped");
    assert!(!dir.path().join(".rec-stop").exists());
    assert!(!dir.path().join(".record-only").exists());
    assert!(!dir.path().join(".transcriber-started").exists());
}
