//! ozen control. Owns the recorder and transcriber processes; the menu bar app only asks it.
#[cfg(target_os = "macos")]
mod app_bundle;
#[cfg(not(target_os = "macos"))]
#[path = "app_bundle_other.rs"]
mod app_bundle;
mod app_plist;
// the panel never builds a Place (only the macOS app does), so its items are unused here
#[cfg(not(target_os = "macos"))]
#[allow(dead_code)]
#[path = "bin/bar/auto.rs"]
mod auto;
mod clips;
mod compare;
mod crdt;
#[cfg(target_os = "macos")]
mod dmg;
mod ecapa;
mod error;
mod eval;
mod eval_overlap;
mod fast;
mod fixes;
mod hearing;
#[cfg(target_os = "macos")]
mod icon;
mod ignore;
mod last_speaker;
mod lines_lock;
mod low_disk_alert;
mod mcp;
// The Windows recorder and `ozen mic` use it; elsewhere it is built only for its tests.
#[cfg(any(windows, test))]
#[allow(dead_code)]
mod meeting_apps;
mod meetings;
mod merge;
#[cfg(any(target_os = "macos", windows))]
mod mic;
mod one_at_a_time;
mod overlap;
mod panel;
mod places;
mod platform;
mod procs;
mod retrain_error;
mod separate;
mod server;
mod sync;
mod tag_menu;
mod text;
mod timebar;
mod train;
mod transcribe;
mod transcribe_io;
mod voices;
#[cfg(not(target_os = "macos"))]
mod web;
mod weights;
mod whisper;

#[cfg(target_os = "macos")]
use app_bundle::drop_script_envs;
use app_bundle::{build_app, prepare, prepare_rec};
use procs::{Signal, ours, running, signal};
use retrain_error::RetrainError;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::thread::sleep;
use std::time::Duration;

const USAGE: &str = "\
ozen control: start | pause | resume | stop | record | process | priority | model | models | status | health | look | fix | eval | compare | tag | ignore | play | tag-menu | mic | transcript | unsure | controls | voices | name | rename | forget | retrain | merge | sync | show | place | places | meetings | gather | live | open | app | bar | mcp
macOS only (other systems say so): priority low|normal, play, look, open, app, bar, dmg, the location in
place/places, sync keys and pairing, and the menu bar record mode. Windows records too: start, resume, record,
pause, stop and mic work there.

  start/resume  record + transcribe
  pause         stop recording; transcriber stays loaded so resume is instant
  stop          stop recording, finish transcribing what's queued, then exit
  record        record only: chunks queue up in chunks/ untranscribed until `process` (stop ends it)
  process [stop]
                transcribe the queued chunks without recording, then exit; while recording, keeps
                transcribing live until the recording stops. `process stop` stops transcribing
  priority [low|normal]
                low runs the transcriber at macOS background priority (it yields CPU, disk and GPU to other
                apps, so the transcript can lag), now and on every start; no argument prints the current one
  model [whisper|fast|mine|server|URL [NAME]]
                the speech-to-text model: whisper writes punctuation, fast is much faster, mine is fast trained on
                your voice (models/fast/mine.safetensors). URL (http or https) is a server with an OpenAI-compatible
                transcription API: your audio goes to it. NAME is its model; OZEN_STT_KEY is its API key. `server`
                picks the saved one. No argument prints the current one
  models        JSON: the panel's Model menu
  status        prints recording | paused | stopping | processing | stopped
  look [N]      screenshot to screen-small.png and print the last N transcript lines (default 40)
  eval [--vocab 0,10,30,60] [--repeat 0,1,2,3] [--real] [--fresh]
                score learning settings on a fixed set of spoken lines (see src/eval.rs)
  eval-overlap [ami] [he] [call] [--n 20]
                score separating people talking at once on real speech (see src/eval_overlap.rs)
  compare [N]   transcribe the last N chunks with speech in recent/ (default 6) with stock Whisper, the
                Hebrew model and Hebrew + vocabulary, to judge a model or prompt change on your own speech
  fix ID [TEXT] correct a transcript line (empty clears); relearns the words and corrections the transcriber uses
  tag ID [NAME] set who said a transcript line (empty clears), then retrain
  ignore ID...  tag transcript lines as a new voice to ignore (a video playing nearby: Ignored, Ignored 2...),
                then retrain; `tag ID 'Ignored 2'` adds a line to one you already ignore
  play ID|stop  play a line's audio, to hear who said it before tagging (kept a week if ozen isn't sure)
  tag-menu ID   JSON: the panel's menu for tagging that line (play, people, new person, ignore, clear)
  mic           JSON: the meeting app using the microphone now, {\"app\": \"Zoom\"} or {\"app\": null}
  transcript [PENDING]
                JSON: the panel's transcript (last 400 lines), timeline bars, Review queue and footer;
                PENDING is {\"tags\": {id: name}, \"fixes\": {id: text}} the panel set but hasn't written yet
  unsure        JSON: untagged lines ozen isn't sure who said, most uncertain first, and when each leaves Review
  controls STATE [split]
                JSON: the panel's Start/Pause/Stop buttons for that recorder state
  voices        JSON: people, this run's unnamed speakers and ignored voices, with line counts and recent lines
  name NAME ID...
                tag those lines as NAME (an unnamed speaker's lines, from `voices`), then retrain
  rename FROM TO
                move every line tagged FROM to TO (an existing TO merges them), then retrain; TO Ignored
                makes FROM a new ignored voice
  forget NAME   clear every tag NAME on this Mac, then retrain; `forget 'Ignored 2'` stops ignoring that voice
  retrain       rebuild voiceprints, labels and the ignored voices from all tags
  merge DIR     merge another ozen folder's lines, tags, fixes, places and vocabulary into this one (another
                Mac's, a backup), then relearn and retrain; merging is safe to repeat (src/crdt.rs)
  show [N]      print the last N transcript lines (default 40), speakers corrected by your tags
  health        prints one line per problem (recording blocked or on hold, silent mic, transcriber down or behind)
  place [--restart]
                where you are and which place that is (JSON); keeps a location watcher running while some place
                has coordinates. --restart replaces the watcher (after sleep)
  places here N set place N (from 0, as in the Places window) to where you are now
  meetings      list past meetings: id, start, minutes, lines, first words (tab separated)
  gather [--kev] ID...
                write those meetings into context/<now>/ to start Claude Code or Hermes in; --kev also adds
                the ones local Kev (localhost:8009) judges related. Prints the files written, then the folder
  live [--open claude|hermes]
                write the meeting happening now into context/live/ and print the folder; a background
                live-sync keeps it current every 15s until the meeting ends. --open also starts that agent there
  open DIR claude|hermes|finder
                start that agent (or Finder) in a folder written by gather or live
  app           macOS: build Ozen.app into ~/Applications (open it from Spotlight/Launchpad).
                Windows and Linux: serve the panel on 127.0.0.1 (a tray icon on Windows); one per folder
  bar           build if needed and open Ozen.app (its buttons call this binary)
  dmg APP OUT   pack APP (a built Ozen.app) into the release DMG at OUT
  mcp           MCP server on stdio: agents read and edit meetings, lines, speakers, places and vocab";

#[cfg(target_os = "macos")] // only the macOS app bundle copies it
const REC_BUILT: &str = "target/release/rec"; // src/bin/rec/main.rs, built by cargo alongside this CLI
const LOCATE_BUILT: &str = "target/release/locate"; // src/bin/locate.rs
const LOCATE_BIN: &str = "target/locator/locate";
// Process command lines show a binary's path with `/` (Unix) or `\` (Windows, with `.exe`): both forms match.
const LOCATE: &str = r"^target[/\\]locator[/\\]locate(\.exe)? watch"; // the watcher `place` keeps running
// macOS lists a bare binary under its file name in Privacy & Security, so run a copy named ozen.
const REC_BIN: &str = if cfg!(windows) {
    r"target\release\rec.exe"
} else {
    "target/recorder/ozen"
};
const REC_STOP: &str = ".rec-stop"; // Windows has no SIGINT for the recorder: ozen writes this, the recorder removes it
const NOT_SEPARATED: &str = "not-separated"; // Windows: call and computer audio can't be told apart on this version
// The old path too, so pause/stop still reach a recorder started before the rename.
const REC: &str = r"^target[/\\](recorder[/\\]ozen|release[/\\]rec)(\.exe)? chunks"; // anchored so the process scan never matches shells that merely mention the command
// The Python transcriber too, so stop and restarts still reach one started before the port to Rust.
const TR: &str = r"[/\\]ozen(\.exe)? transcribe chunks|uv run transcribe\.py chunks|python3 transcribe\.py chunks";
const DRAIN: &str = r"[/\\]ozen(\.exe)? drain$"; // the detached helper `stop` leaves behind
const PROCESS: &str = r"[/\\]ozen(\.exe)? process-queue$"; // the detached helper `process` leaves behind
const RECORD_ONLY: &str = ".record-only"; // recording started by `record`: no transcriber is kept running for it
const PROCESSING: &str = ".processing"; // `process` asked to transcribe the queue; removed when it's done or stopped
const LOW_PRIORITY: &str = ".low-priority"; // `priority low`: the transcriber runs at macOS background priority
const LIVE_SYNC: &str = r"[/\\]ozen(\.exe)? live-sync$"; // keeps context/live/ current while the meeting goes on
/// Tests that chdir into a temp dir hold this: the working directory is shared by every test thread.
#[cfg(test)]
static CWD: std::sync::Mutex<()> = std::sync::Mutex::new(());
const BLOCKED: &str = "declined TCCs"; // ScreenCaptureKit's error when the recording permission is missing

/// The checkout holding the sources, chunks and logs: the one this binary sits in (`<root>/target/release/ozen`),
/// so a prebuilt release unpacked anywhere works; else the one it was built from (`cargo test`, odd layouts).
pub fn root() -> String {
    if let Ok(dir) = std::env::var("OZEN_DIR")
        && !dir.is_empty()
    {
        return dir; // the bar app sets it; tests point it at a sample folder
    }
    std::env::current_exe()
        // through a symlink like ~/.local/bin/ozen; Windows' canonical paths (\\?\) don't take the joins below
        .and_then(|e| {
            if cfg!(windows) {
                Ok(e)
            } else {
                e.canonicalize()
            }
        })
        .ok()
        .and_then(|e| Some(e.parent()?.parent()?.parent()?.to_path_buf()))
        .filter(|r| r.join("Cargo.toml").exists())
        .map_or(env!("CARGO_MANIFEST_DIR").into(), |r| {
            r.display().to_string()
        })
}

fn home() -> String {
    std::env::home_dir().map_or_else(String::new, |h| h.display().to_string())
}

/// Launched from Ozen.app the PATH is launchd's minimal one: add where uv and ffmpeg usually live.
fn cmd(program: &str) -> Command {
    let h = home();
    let extra = [
        format!("{h}/.local/bin"),
        format!("{h}/.cargo/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
    ];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = extra
        .into_iter()
        .map(PathBuf::from)
        .chain(std::env::split_paths(&path));
    let mut c = Command::new(program);
    match std::env::join_paths(dirs) {
        Ok(p) => drop(c.env("PATH", p)),
        Err(e) => eprintln!("{}", error::PathNotExtended(program, e)),
    }
    c
}

fn ok(c: &mut Command) -> bool {
    c.status().is_ok_and(|s| s.success())
}

/// What was created or opened in the ozen folder, or the end of the command with what could not be.
fn written<T>(what: &'static str, r: std::io::Result<T>) -> T {
    r.unwrap_or_else(|e| {
        eprintln!("{}", error::FolderWrite(what, e));
        exit(1);
    })
}

fn now() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

/// Keep start.log bounded: at `start`, move a log past 1 MiB aside to start.log.1 (one generation kept).
/// Processes already running keep appending to the moved file until they restart; nothing is lost.
fn rotate_log() {
    if fs::metadata("start.log").is_ok_and(|m| m.len() > 1 << 20) {
        let _ = fs::rename("start.log", "start.log.1");
    }
}

fn log() -> File {
    written(
        "start.log",
        OpenOptions::new()
            .create(true)
            .append(true)
            .open("start.log"),
    )
}

/// Own process group, so it outlives whoever asked (a closing shell or the app).
fn spawn_detached(c: &mut Command, out: Stdio, err: Stdio) {
    if let Err(e) = crate::platform::detach(c.stdin(Stdio::null()).stdout(out).stderr(err)).spawn()
    {
        eprintln!("failed to start {c:?}: {e}");
        exit(1);
    }
}

/// Pause and stop: SIGINT makes the recorder flush its chunk first. Windows has no such signal, so ozen asks with a file.
fn stop_recorder() {
    if cfg!(windows) && running(REC) {
        // a stop that was not asked for must not read as done: the recorder would go on
        if let Err(e) = File::create(REC_STOP) {
            eprintln!("{}", error::StopNotAsked(e));
            exit(1);
        }
    } else {
        signal(Signal::Interrupt, REC);
    }
}

/// A recorder still stopping (on Windows it sees the request within 200 ms) must exit before another starts.
fn wait_for_stop() {
    // Still up after 3 s: taking the request back would leave it to exit later with nothing started in its place.
    wait_while(15, || Path::new(REC_STOP).exists() && running(REC));
    let _ = fs::remove_file(REC_STOP);
}

/// Waits up to `tries` times 200 ms for the recorder to be done, and ends with an error if it is not.
fn wait_while(tries: u32, busy: impl Fn() -> bool) {
    for _ in 0..tries {
        if !busy() {
            return;
        }
        sleep(Duration::from_millis(200));
    }
    if busy() {
        eprintln!("{}", error::StillStopping);
        exit(1);
    }
}

fn chunks_waiting() -> usize {
    fs::read_dir("chunks").map_or(0, |d| {
        d.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "wav"))
            .count()
    })
}

/// A rebuild re-signs rec ad hoc, which can revoke the permission. The transcriber logs to the same
/// file, so judge by the recorder's last start event, not the last line.
fn recorder_blocked(log: &str) -> bool {
    log.lines()
        .rfind(|l| l.contains(BLOCKED) || l.starts_with("recording to"))
        .is_some_and(|l| l.contains(BLOCKED))
}

const TR_LOCK: &str = ".transcriber.lock"; // held by the running transcriber for as long as it runs
const RT_LOCK: &str = ".retrain.lock"; // held by the running retrain
const RT_AGAIN: &str = ".retrain-again"; // a retrain was asked for while one ran: run once more
const START_LOCK: &str = ".start.lock"; // held while a command checks what's running and starts what's missing
const TR_STARTED: &str = ".transcriber-started"; // when it was last launched, to pace automatic restarts

fn start_transcriber() {
    // First: the pull below can take seconds, and a `status` poll in between would start a second transcriber.
    let _ = File::create(TR_STARTED);
    if !train::pull_registry() {
        let _ = std::io::Write::write_all(
            &mut log(),
            b"voices registry pull failed; using local copy\n",
        );
    }
    text::mark_junk();
    spawn_detached(
        Command::new(std::env::current_exe().expect("own path")).args([
            "transcribe",
            "chunks",
            "transcript.txt",
        ]),
        log().into(),
        log().into(),
    );
    if Path::new(LOW_PRIORITY).exists() {
        set_priority(true);
    }
}

/// Moves this checkout's transcriber in or out of macOS background priority. Process-wide on purpose:
/// `taskpolicy -b` at launch would mark the threads instead, and `-B` can't undo that.
fn set_priority(low: bool) {
    if !cfg!(target_os = "macos") {
        return; // `ozen priority` refuses it first
    }
    for pid in ours(TR) {
        let _ = cmd("taskpolicy")
            .args([if low { "-b" } else { "-B" }, "-p", &pid.to_string()])
            .status();
    }
}

/// While recording, a transcriber that died gets restarted. The app polls `status` every 2s, so this is the
/// supervisor. At most once a minute, so one that crashes on start doesn't respawn in a tight loop.
/// Waits for any other command that is starting the recorder or transcriber, then holds the turn until the returned
/// file drops. Without it, two `start`s at once both see nothing running and both spawn: two recorders record every
/// chunk twice.
fn starting() -> File {
    written(
        START_LOCK,
        File::create(START_LOCK).and_then(|f| f.lock().map(|()| f)),
    )
}

fn restart_dead_transcriber() {
    let _turn = starting();
    let recent = fs::metadata(TR_STARTED)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(60)));
    if !recent && !running(TR) {
        let _ = std::io::Write::write_all(
            &mut log(),
            b"transcriber not running while recording; restarting it\n",
        );
        start_transcriber();
    }
}

/// Hand the transcriber to a detached `process-queue`, which stops it once the queue is transcribed.
fn start_processing() {
    written(PROCESSING, File::create(PROCESSING));
    if !running(PROCESS) {
        let me = std::env::current_exe().expect("own path");
        spawn_detached(
            Command::new(me).arg("process-queue"),
            Stdio::null(),
            Stdio::null(),
        );
    }
}

/// Rebuild the people's voiceprints and labels; then add the voices to ignore on top, even if training failed.
/// One retrain at a time per checkout (sync's and a tag's would overwrite each other's labels); one
/// asked for while another runs is run by that one right after, on fresh inputs. So a caller that finds
/// one running gets `Ok` at once: the holder runs it again and reports any failure.
fn retrain() -> Result<(), RetrainError> {
    let mut failed = None;
    one_at_a_time::run(RT_LOCK, RT_AGAIN, || {
        // (the panic hook has already printed the cause)
        if std::panic::catch_unwind(|| train::retrain(true)).is_err() {
            failed.get_or_insert(RetrainError::Train);
        }
        if std::panic::catch_unwind(ignore::apply).is_err() {
            failed.get_or_insert(RetrainError::Ignore);
        }
    });
    failed.map_or(Ok(()), Err)
}

/// `retrain`, for a command: a failure prints what to do and exits with the error's code.
fn retrain_or_exit() {
    if let Err(e) = retrain() {
        eprintln!("{e}");
        exit(e.code());
    }
}

fn main() {
    let cwd = std::env::current_dir().unwrap_or_default();
    // The repo is where the sources, chunks and logs live, wherever this is called from.
    std::env::set_current_dir(root()).expect("cd to the ozen checkout");
    let app = format!("{}/Applications/Ozen.app", home());
    let name = std::env::args().nth(1).unwrap_or_default();
    // these need macOS's menu bar, screen or app bundle tools: off macOS they stop here (mic also works on Windows)
    let macos_only = ["bar", "dmg", "look", "open"];
    if !cfg!(target_os = "macos")
        && (macos_only.contains(&name.as_str()) || (name == "mic" && !cfg!(windows)))
    {
        eprintln!("{}", error::Unsupported(&format!("ozen {name}")));
        exit(1);
    }
    match name.as_str() {
        "start" | "resume" => {
            let _turn = starting();
            wait_for_stop();
            rotate_log();
            if !prepare_rec() {
                exit(1);
            }
            written("chunks/", fs::create_dir_all("chunks"));
            // Live again: the transcriber stays loaded across pauses, not just until the queue empties.
            let _ = fs::remove_file(RECORD_ONLY);
            let _ = fs::remove_file(PROCESSING);
            if !running(TR) {
                start_transcriber();
            }
            if !running(REC) {
                spawn_detached(cmd(REC_BIN).arg("chunks"), log().into(), log().into());
            }
        }
        "pause" => stop_recorder(),
        "record" => {
            let _turn = starting();
            wait_for_stop();
            rotate_log();
            if !prepare_rec() {
                exit(1);
            }
            written("chunks/", fs::create_dir_all("chunks"));
            written(RECORD_ONLY, File::create(RECORD_ONLY));
            // A live transcriber already running keeps going as processing, so nothing heard so far waits.
            if running(TR) {
                start_processing();
            }
            if !running(REC) {
                spawn_detached(cmd(REC_BIN).arg("chunks"), log().into(), log().into());
            }
        }
        "model" => match hearing::choose(
            Path::new(""),
            std::env::args().nth(2).as_deref(),
            std::env::args().nth(3).as_deref(),
        ) {
            Ok(m) => println!("{}", m.id()),
            Err(e) => {
                eprintln!("{e}");
                exit(1);
            }
        },
        "models" => println!("{}", hearing::menu(Path::new(""))),
        "priority" => {
            let arg = std::env::args().nth(2);
            if !cfg!(target_os = "macos") && matches!(arg.as_deref(), Some("low" | "normal")) {
                eprintln!("{}", error::Unsupported("ozen priority"));
                exit(1);
            }
            let low = match arg.as_deref() {
                Some("low") => {
                    written(LOW_PRIORITY, File::create(LOW_PRIORITY));
                    true
                }
                Some("normal") => {
                    let _ = fs::remove_file(LOW_PRIORITY);
                    false
                }
                _ => {
                    println!(
                        "{}",
                        if Path::new(LOW_PRIORITY).exists() {
                            "low"
                        } else {
                            "normal"
                        }
                    );
                    return;
                }
            };
            set_priority(low); // a running transcriber switches now; one started later reads the file
        }
        "process" if std::env::args().nth(2).as_deref() == Some("stop") => {
            let _ = fs::remove_file(PROCESSING);
            signal(Signal::Term, TR); // chunks are deleted only once transcribed, so the rest waits for the next run
        }
        "process" => {
            let _turn = starting();
            written("chunks/", fs::create_dir_all("chunks"));
            if !running(TR) {
                start_transcriber();
            }
            start_processing();
        }
        // Keep the transcriber running until the queue is empty and nothing is recording, then stop it.
        "process-queue" => {
            while Path::new(PROCESSING).exists() {
                if !running(REC) && chunks_waiting() == 0 {
                    signal(Signal::Term, TR);
                    let _ = fs::remove_file(PROCESSING);
                    break;
                }
                restart_dead_transcriber();
                sleep(Duration::from_secs(2));
            }
        }
        // Record only: no transcriber to drain. A `process` run finishes the queue by itself.
        "stop" if Path::new(RECORD_ONLY).exists() => {
            let _turn = starting(); // or this could remove the flag of a `record` started meanwhile
            stop_recorder();
            // `status` must not see the recorder without .record-only: it would start a transcriber
            wait_while(25, || running(REC));
            let _ = fs::remove_file(RECORD_ONLY);
        }
        "stop" => {
            stop_recorder();
            written(".stopping", File::create(".stopping"));
            let me = std::env::current_exe().expect("own path");
            spawn_detached(Command::new(me).arg("drain"), Stdio::null(), Stdio::null());
        }
        // Let the transcriber drain queued chunks (max 2 min) so the last words aren't lost.
        "drain" => {
            for _ in 0..120 {
                if (chunks_waiting() == 0 && !running(REC)) || !running(TR) {
                    break;
                }
                sleep(Duration::from_secs(1));
            }
            signal(Signal::Term, TR);
            let _ = fs::remove_file(".stopping");
        }
        "status" => {
            if Path::new(PROCESSING).exists() && !running(PROCESS) {
                let _ = fs::remove_file(PROCESSING); // its helper was killed
            }
            // read before and after the process scan: `stop` removes it once the recorder has exited, `record`
            // creates it before it starts one
            let record_only = Path::new(RECORD_ONLY).exists();
            let state = if running(REC) {
                if !record_only && !Path::new(RECORD_ONLY).exists() {
                    restart_dead_transcriber();
                }
                "recording"
            } else if Path::new(PROCESSING).exists() {
                "processing"
            // .stopping outlives a drain that was killed; without the drain it's stale, not "stopping"
            } else if Path::new(".stopping").exists() && running(TR) && running(DRAIN) {
                "stopping"
            } else if running(TR) {
                let _ = fs::remove_file(".stopping");
                "paused"
            } else {
                let _ = fs::remove_file(".stopping");
                "stopped"
            };
            sync::run::keep(log);
            println!("{state}");
        }
        "health" => {
            // Place switching doesn't depend on recording: say why it can't see where you are.
            // Not while the menu bar app supplies the location instead (it touches here.json.app each poll).
            let error = format!("{}.error", places::HERE);
            let supplied = fs::metadata(format!("{}.app", places::HERE))
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 30));
            if places::tracked(&places::load(places::FILE))
                && !supplied
                && let Ok(why) = fs::read_to_string(&error)
            {
                println!("Place switching is off: {}", why.trim());
            }
            // Sync runs whether or not this Mac records.
            sync::health().iter().for_each(|l| println!("{l}"));
            hearing::health(Path::new(""))
                .iter()
                .for_each(|l| println!("{l}"));
            if !running(REC) {
                if recorder_blocked(&String::from_utf8_lossy(
                    &fs::read("start.log").unwrap_or_default(),
                )) {
                    println!(
                        "Recording blocked: allow Ozen in System Settings > Privacy & Security > Screen & System Audio Recording, then press Start"
                    );
                }
                return;
            }
            if let Some(alert) = low_disk_alert::check() {
                println!("{alert}");
            }
            if Path::new("no-display").exists() {
                println!(
                    "Recording on hold: the screen is asleep or locked. It resumes when you wake it"
                );
            }
            // Windows words these its own way: its settings page is Settings > System > Sound.
            let sound = if cfg!(windows) {
                "Settings > System > Sound"
            } else {
                "System Settings > Sound"
            };
            if let Ok(error) = fs::read_to_string("capture-error") {
                if cfg!(windows) {
                    println!("Recording problem: {error}. Retrying every 10s");
                } else {
                    println!(
                        "Recording paused: capture failed to start ({error}). Retrying every 10s"
                    );
                }
            }
            if Path::new(NOT_SEPARATED).exists() {
                println!("Call and computer audio are not separated on this Windows version");
            }
            if let Ok(names) = fs::read_to_string("mic-fallback")
                && let Some((using, silent)) = names.split_once('\n')
            {
                println!(
                    "Using {using} because {silent} is silent. Pick an input in {sound} to switch"
                );
            }
            if let Ok(device) = fs::read_to_string("mic-silent") {
                println!("Microphone is silent ({device}): pick another input in {sound}");
            }
            let n = chunks_waiting();
            if Path::new(RECORD_ONLY).exists() && !Path::new(PROCESSING).exists() {
                // recording without transcribing is what was asked for
            } else if !running(TR) {
                println!(
                    "Transcriber stopped, {n} chunks waiting: restarting it automatically (details in start.log)"
                );
            } else if n > 12 {
                // >1 min behind (call+mic+local per 15s); first run also downloads the models
                println!("Transcriber catching up: {n} chunks waiting");
            }
        }
        // Snapshot for answering a question mid-meeting: screen image + recent transcript.
        "look" => {
            let n = std::env::args().nth(2).unwrap_or_else(|| "40".into());
            if ok(cmd("screencapture").args(["-x", "-D1", "screen.png"]))
                && ok(cmd("sips")
                    .args(["-Z", "1280", "screen.png", "--out", "screen-small.png"])
                    .stdout(Stdio::null()))
            {
                println!("screen: {}/screen-small.png", root());
            }
            fixes::show(n.parse().unwrap_or(40)); // speakers corrected by your tags, text by your fixes
        }
        "eval" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            if let Err(e) = eval::run(&args) {
                eprintln!("{e}");
                exit(1);
            }
        }
        "eval-overlap" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            if let Err(e) = eval_overlap::run(&args) {
                eprintln!("{e}");
                exit(1);
            }
        }
        "compare" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            if let Err(e) = compare::run(&args) {
                eprintln!("{e}");
                exit(1);
            }
        }
        "fix" => {
            let (Some(id), text) = (
                std::env::args().nth(2),
                std::env::args().nth(3).unwrap_or_default(),
            ) else {
                println!("{USAGE}");
                exit(2);
            };
            if let Err(e) = fixes::fix(&id, text.trim()) {
                eprintln!("{e}");
                exit(1);
            }
        }
        // Where you are and which place that is, as JSON for the menu bar (polled with status). Keeps a
        // location watcher running while some place has coordinates, and stops it once none does.
        // --restart replaces the watcher (after wake).
        "place" => {
            let ps = places::load(places::FILE);
            if !places::tracked(&ps) {
                signal(Signal::Term, LOCATE);
                let _ = fs::remove_file(places::HERE);
                let _ = fs::remove_file(format!("{}.error", places::HERE));
                return println!(r#"{{"here":null,"place":null}}"#);
            }
            if !cfg!(target_os = "macos") {
                // the reason goes in the answer, so a poll prints no message
                let why = error::Unsupported("location").to_string();
                return println!(
                    "{}",
                    serde_json::json!({"here": null, "place": null, "unsupported": why})
                );
            }
            // After sleep the Mac may have moved: a new watcher sends a fresh fix; here.json holds the old one till then.
            if std::env::args().any(|a| a == "--restart") {
                signal(Signal::Term, LOCATE);
                sleep(Duration::from_millis(200));
            }
            let _ = File::create(format!("{}.asked", places::HERE)); // the watcher's heartbeat
            // A watcher that stopped on a permission problem (FILE.error) is retried each minute, not each poll.
            let error = format!("{}.error", places::HERE);
            let backing_off = fs::metadata(&error)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 60));
            if !backing_off && !running(LOCATE) && prepare(LOCATE_BUILT, LOCATE_BIN) {
                spawn_detached(
                    cmd(LOCATE_BIN).args(["watch", places::HERE]),
                    Stdio::null(),
                    log().into(),
                );
            }
            let here: serde_json::Value = fs::read(places::HERE)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            let (Some(lat), Some(lon), Some(t)) = (
                here["lat"].as_f64(),
                here["lon"].as_f64(),
                here["t"].as_f64(),
            ) else {
                return println!(r#"{{"here":null,"place":null}}"#);
            };
            let place = places::at(&ps, lat, lon)
                .map(|p| serde_json::json!({"label": p.label, "action": p.action}));
            println!(
                "{}",
                serde_json::json!({"here": {"lat": lat, "lon": lon, "age": now() - t}, "place": place})
            );
        }
        // Set a place's coordinates to where you are now.
        "places" => {
            let a: Vec<String> = std::env::args().skip(2).collect();
            let ["here", i] = a.iter().map(String::as_str).collect::<Vec<_>>()[..] else {
                eprintln!("usage: ozen places here N");
                exit(2);
            };
            let Ok(i) = i.parse::<usize>() else {
                eprintln!("{i} isn't a place number");
                exit(2);
            };
            if !prepare(LOCATE_BUILT, LOCATE_BIN) {
                exit(1);
            }
            let out = cmd(LOCATE_BIN)
                .arg("once")
                .stderr(Stdio::inherit())
                .output()
                .expect("run locate");
            let fix: Vec<f64> = String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .filter_map(|w| w.parse().ok())
                .collect();
            let [lat, lon, _] = fix[..] else {
                exit(out.status.code().unwrap_or(1))
            };
            if let Err(e) = places::set_location(places::FILE, i, lat, lon) {
                eprintln!("{e}");
                exit(1);
            }
            println!("{lat} {lon}");
        }
        "meetings" => {
            for m in meetings::all().iter().rev() {
                println!("{}", m.row());
            }
        }
        "gather" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let ids: Vec<String> = args.iter().filter(|a| *a != "--kev").cloned().collect();
            match meetings::gather(&ids, args.iter().any(|a| a == "--kev")) {
                // the transcripts it wrote, then the folder on the last line
                Ok((dir, files)) => println!(
                    "{}{dir}",
                    files.iter().map(|f| f.clone() + "\n").collect::<String>()
                ),
                Err(e) => {
                    eprintln!("{e}");
                    exit(1);
                }
            }
        }
        "live" => {
            let open = std::env::args().skip_while(|a| a != "--open").nth(1);
            match meetings::live(now()).and_then(|dir| {
                if !running(LIVE_SYNC) {
                    let me = std::env::current_exe().map_err(|e| e.to_string())?;
                    spawn_detached(
                        Command::new(me).arg("live-sync"),
                        Stdio::null(),
                        Stdio::null(),
                    );
                }
                open.map_or(Ok(()), |what| meetings::open(&dir, &what))?;
                Ok(dir)
            }) {
                Ok(dir) => println!("{dir}"),
                Err(e) => {
                    eprintln!("{e}");
                    exit(1);
                }
            }
        }
        // What the panel calls when you tag a line: who said it, or a voice to ignore.
        "tag" => {
            let Some(id) = std::env::args().nth(2) else {
                println!("{USAGE}");
                exit(2);
            };
            ignore::tag(&[id], &std::env::args().nth(3).unwrap_or_default());
            retrain_or_exit();
        }
        // Rewrites context/live/ every 15s until no line has arrived for 10 minutes: the meeting is over.
        "live-sync" => {
            while {
                sleep(Duration::from_secs(15));
                meetings::live(now()).is_ok()
            } {}
        }
        "open" => {
            let a: Vec<String> = std::env::args().skip(2).collect();
            let [dir, what] = a.as_slice() else {
                eprintln!("usage: ozen open DIR claude|hermes|finder");
                exit(2);
            };
            if let Err(e) = meetings::open(dir, what) {
                eprintln!("{e}");
                exit(1);
            }
        }
        "ignore" => {
            let ids: Vec<String> = std::env::args().skip(2).collect();
            if ids.is_empty() {
                println!("{USAGE}");
                exit(2);
            }
            ignore::tag(&ids, &ignore::fresh(&crdt::read_map("tags.json")));
            retrain_or_exit();
        }
        "retrain" => retrain_or_exit(),
        "merge" => merge::cli(&cwd, USAGE),
        "sync" => sync::cli(),
        // The meeting app using the microphone now: {"app": "Zoom"} or {"app": null}. Meetings mode polls it.
        #[cfg(any(target_os = "macos", windows))]
        "mic" => println!("{}", serde_json::json!({"app": mic::meeting_app()})),
        "voices" => println!("{}", serde_json::Value::from(voices::list())),
        "timebar" => println!("{}", timebar::json()),
        "tag-menu" | "unsure" | "transcript" | "controls" => panel::cli(USAGE),
        "play" => clips::cli(USAGE),
        "name" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            match args.split_first() {
                Some((name, ids)) if !name.trim().is_empty() && !ids.is_empty() => {
                    ignore::tag(ids, name)
                }
                _ => {
                    println!("{USAGE}");
                    exit(2);
                }
            }
            retrain_or_exit();
        }
        "rename" | "forget" => {
            let from = std::env::args().nth(2).unwrap_or_default();
            let to = if std::env::args().nth(1).as_deref() == Some("forget") {
                String::new()
            } else {
                std::env::args().nth(3).unwrap_or_default()
            };
            if from.is_empty()
                || (to.trim().is_empty() && std::env::args().nth(1).as_deref() == Some("rename"))
            {
                println!("{USAGE}");
                exit(2);
            }
            // Ignoring a person starts a voice of its own rather than merging into the other ignored ones.
            let to = if to == ignore::IGNORE && from != to {
                ignore::fresh(&crdt::read_map("tags.json"))
            } else {
                to
            };
            match voices::retag(&from, &to) {
                Ok(n) => println!("retagged {n} lines"),
                Err(e) => {
                    eprintln!("{e}");
                    exit(1);
                }
            }
            retrain_or_exit();
        }
        "transcribe" => {
            // One transcriber per checkout, whoever starts it (start, process, the app's status poll): a second one
            // would load the models twice and could transcribe a chunk twice. macOS drops the lock when this exits.
            let lock = written(TR_LOCK, File::create(TR_LOCK));
            if lock.try_lock().is_err() {
                println!("another transcriber is running in this checkout; exiting");
                return;
            }
            let arg = |i| std::env::args().nth(i).unwrap_or_default();
            if let Err(e) = transcribe::run(Path::new(&arg(2)), Path::new(&arg(3))) {
                eprintln!("{e}");
                exit(1);
            }
        }
        "show" => fixes::show(
            std::env::args()
                .nth(2)
                .and_then(|n| n.parse().ok())
                .unwrap_or(40),
        ),
        "mcp" => mcp::serve(),
        #[cfg(target_os = "macos")]
        "app" => {
            if !build_app(&app) {
                exit(1);
            }
            println!("installed {app}");
            drop_script_envs();
        }
        #[cfg(not(target_os = "macos"))]
        "app" => web::run(),
        #[cfg(target_os = "macos")]
        "dmg" => {
            let a: Vec<String> = std::env::args().skip(2).collect();
            let [app, out] = &a[..] else {
                eprintln!("usage: ozen dmg <Ozen.app> <out.dmg>");
                exit(2);
            };
            // relative paths are the caller's, not the checkout main() moved into
            let abs = |p: &str| {
                std::path::absolute(Path::new(&cwd).join(p))
                    .unwrap()
                    .display()
                    .to_string()
            };
            if let Err(e) = dmg::build(&abs(app), &abs(out)) {
                eprintln!("dmg: {e}");
                exit(1);
            }
        }
        "bar" => {
            if !build_app(&app) {
                exit(1);
            }
            let _ = cmd("open").arg(&app).status();
        }
        _ => {
            println!("{USAGE}");
            exit(2);
        }
    }
}

// The recorder's chunk writer, so a test can write a chunk and read it back (transcribe_io_tests.rs).
#[cfg(test)]
#[allow(dead_code)]
#[path = "bin/rec/chunks.rs"]
mod chunks;
#[cfg(test)]
#[allow(dead_code)]
#[path = "bin/rec/cut.rs"]
mod cut;

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
