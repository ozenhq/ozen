#![cfg(any(windows, target_os = "linux"))]
//! Prepared speech and noise chunks through the real transcriber, with the speech model on a local stub server, then
//! the commands that read the result. macOS is left out: `start` there records the real microphone. The first run
//! downloads the voiceprint model into the sample folder (the repo's models/ is copied instead when it has it).
use assert_cmd::Command;
use serde_json::{Value, json};
use std::f32::consts::TAU;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::Stdio;
use std::thread::sleep;
use std::time::{Duration, Instant};

const SAID: &str = "the quarterly numbers look good";
const ECAPA: &str = "models/ecapa/embedding_model.ckpt";

/// A transcription server that answers `SAID` to every clip. Returns its URL.
fn stub() -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr().to_ip().unwrap());
    std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let answer = json!({ "text": SAID }).to_string();
            let _ = request.respond(tiny_http::Response::from_string(answer));
        }
    });
    url
}

/// A 4 s chunk as the recorder writes it: faint noise, with 2 s of a voice-like buzz when `speech`.
fn chunk(path: &Path, speech: bool) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    let mut seed = 1u32;
    for i in 0..4 * 48000u32 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut s = ((seed >> 16) as f32 / 65536.0 - 0.5) * 0.002;
        if speech && (48000..3 * 48000).contains(&i) {
            let t = i as f32 / 48000.0;
            let buzz: f32 = (1..20)
                .map(|h| (TAU * 140.0 * h as f32 * t).sin() / h as f32)
                .sum();
            s += 0.15 * buzz * (0.7 + 0.3 * (TAU * 4.0 * t).sin());
        }
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
}

/// A sample folder set to use the stub, with one spoken line on the call, one in the room, and noise on both.
fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let chunks = dir.path().join("chunks");
    fs::create_dir_all(&chunks).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join(ECAPA);
    if repo.exists() {
        fs::create_dir_all(dir.path().join(ECAPA).parent().unwrap()).unwrap();
        fs::copy(repo, dir.path().join(ECAPA)).unwrap();
    }
    // no voice separation: an unreadable file stands in for its 640 MB download
    let separator = dir
        .path()
        .join("models/checkpoints/MossFormer2_SS_16K/last_best_checkpoint.pt");
    fs::create_dir_all(separator.parent().unwrap()).unwrap();
    fs::write(separator, "").unwrap();
    let base = chrono::Utc::now().timestamp_millis() - 600_000;
    for (at, call, mic) in [
        (0, true, false),
        (20_000, false, true),
        (40_000, false, false),
    ] {
        for (tag, speech) in [("call", call), ("local", false), ("mic", mic)] {
            chunk(&chunks.join(format!("{}-{tag}.wav", base + at)), speech);
        }
    }
    ozen(dir.path(), &["model", &stub()]);
    dir
}

fn ozen(dir: &Path, args: &[&str]) -> String {
    let out = Command::cargo_bin("ozen")
        .unwrap()
        .env("OZEN_DIR", dir)
        .env_remove("OZEN_STT_KEY")
        .args(args)
        .assert()
        .success();
    String::from_utf8_lossy(&out.get_output().stdout)
        .trim()
        .to_string()
}

/// Ends this folder's transcriber and recorder when the test ends, however it ends.
struct Stop<'a>(&'a Path);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        // no assert: a panic in a drop during a panic aborts the test and hides the first failure
        let stop = |args: &[&str]| {
            let mut ozen = Command::cargo_bin("ozen").unwrap();
            let _ = ozen.env("OZEN_DIR", self.0).args(args).output();
        };
        if cfg!(windows) {
            stop(&["stop"]);
        }
        stop(&["process", "stop"]);
    }
}

fn wait_for(dir: &Path, what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(
            // below nextest's 300 s kill, so this message and the Stop guard still run
            start.elapsed() < Duration::from_secs(240),
            "{what}; status {}, start.log:\n{}",
            ozen(dir, &["status"]),
            fs::read_to_string(dir.join("start.log")).unwrap_or_default()
        );
        sleep(Duration::from_millis(500));
    }
}

/// Every prepared chunk was transcribed: one call line and one room line, none from the noise.
fn assert_transcript(dir: &Path) {
    let prepared = || {
        fs::read_to_string(dir.join("transcript.txt"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    // lines.jsonl is written after transcript.txt, so both lines are complete once it has two
    wait_for(dir, "no two lines transcribed", || {
        fs::read_to_string(dir.join("lines.jsonl")).is_ok_and(|s| s.matches('\n').count() >= 2)
    });
    let mut lines = prepared();
    lines.sort_by_key(|l| l.contains("(room)"));
    assert_eq!(lines.len(), 2, "{lines:?}");
    for (line, source) in lines.iter().zip(["call", "room"]) {
        assert!(line.ends_with(&format!("({source}): {SAID}")), "{line}");
    }

    let shown: Value = serde_json::from_str(&ozen(dir, &["transcript"])).unwrap();
    assert_eq!(shown["lines"].as_array().map(Vec::len), Some(2), "{shown}");
    let voices: Value = serde_json::from_str(&ozen(dir, &["voices"])).unwrap();
    assert!(voices.to_string().contains(SAID), "{voices}");
    assert_mcp(dir);
}

/// `ozen mcp` lists the lines, then rewrites lines.jsonl: it adds a note and deletes it.
fn assert_mcp(dir: &Path) {
    let mut mcp = std::process::Command::new(assert_cmd::cargo::cargo_bin("ozen"))
        .arg("mcp")
        .env("OZEN_DIR", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = mcp.stdin.take().unwrap();
    let mut from = BufReader::new(mcp.stdout.take().unwrap()).lines();
    let mut id = 0;
    let mut ask = |method: &str, params: Value| -> Value {
        id += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(to, "{request}").unwrap();
        let answer: Value = serde_json::from_str(&from.next().unwrap().unwrap()).unwrap();
        assert!(
            answer["result"].is_object() && answer["result"]["isError"] != true,
            "{method}: {answer}"
        );
        answer["result"].clone()
    };
    ask(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}}),
    );
    let mut call = |name: &str, args: Value| {
        ask("tools/call", json!({"name": name, "arguments": args}))["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(call("list_lines", json!({})).matches(SAID).count(), 2);
    let note: Value =
        serde_json::from_str(&call("create_line", json!({"text": "a note"}))).unwrap();
    call("delete_lines", json!({"ids": [note["id"]]}));
    let left = call("list_lines", json!({}));
    assert_eq!(left.matches(SAID).count(), 2);
    assert!(!left.contains("a note"), "{left}");
    drop(to);
    mcp.wait().unwrap();
}

#[test]
fn process_transcribes_queued_chunks() {
    let dir = folder();
    let _stop = Stop(dir.path());
    ozen(dir.path(), &["process"]);
    assert_transcript(dir.path());
    wait_for(dir.path(), "process did not finish", || {
        ozen(dir.path(), &["status"]) == "stopped"
    });
    // the queue is drained now, so a late line from a noise chunk would show
    let transcript = fs::read_to_string(dir.path().join("transcript.txt")).unwrap();
    assert_eq!(transcript.lines().count(), 2, "{transcript}");
}

/// The whole Windows path: the real recorder (on a machine with no audio device it writes silence), the transcriber
/// beside it, then `stop`. Only on CI: on a PC with audio devices it would record the real microphone.
#[cfg(windows)]
#[test]
fn start_records_transcribes_and_stops() {
    if std::env::var_os("CI").is_none() {
        eprintln!("skipped: set CI=1 to run, it records from this PC's audio devices");
        return;
    }
    let dir = folder();
    let release = dir.path().join("target/release");
    fs::create_dir_all(&release).unwrap();
    fs::copy(assert_cmd::cargo::cargo_bin("rec"), release.join("rec.exe")).unwrap();
    let _stop = Stop(dir.path());
    ozen(dir.path(), &["start"]);
    wait_for(dir.path(), "never recording", || {
        ozen(dir.path(), &["status"]) == "recording"
    });
    assert_transcript(dir.path());
    ozen(dir.path(), &["stop"]);
    wait_for(dir.path(), "stop did not finish", || {
        ozen(dir.path(), &["status"]) == "stopped"
    });
}
