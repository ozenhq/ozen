//! The Windows recorder (`rec.exe`). Three WASAPI sources become WAV chunks through chunks.rs, as on macOS:
//! call = the meeting app's audio, local = all other computer audio, mic = the microphone. Each source has a thread
//! that writes what it gets and fills silence while it gets nothing, so every chunk keeps its time.
#[allow(dead_code)] // the macOS recorder uses the rest
#[path = "../chunks.rs"]
mod chunks;
#[path = "../cut.rs"]
mod cut;
mod devices;
#[allow(dead_code)] // the recorder reports only its own errors
#[path = "../../../error.rs"]
mod error;
#[path = "../../../meeting_apps.rs"]
mod meeting_apps;
#[path = "../../../mic.rs"]
mod mic;
mod stream;

use chunks::{
    CAPTURE_ERROR_FLAG, FALLBACK_FLAG, NOT_SEPARATED_FLAG, Recorder, SILENT_FLAG, STOP,
    checkout_gone, flag, publish_partials,
};
use devices::{array_mic, default_id, input_name};
use error::CaptureError;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};
use stream::{FAILED, Run, Source, failing, open_source};
use wasapi::{Direction, initialize_mta};

/// The sources of one build. With a meeting, `call` is its own audio and `local` the rest; without a separable
/// loopback, `call` takes all computer audio instead. No meeting: `call` is silent and `local` is all computer audio.
fn sources(
    meeting: Option<(&str, u32)>,
    separable: bool,
    mic: Option<String>,
) -> Vec<(Source, &'static str)> {
    let (call, local) = match meeting {
        Some((_, pid)) if separable => (
            Source::Process { pid, include: true },
            Source::Process {
                pid,
                include: false,
            },
        ),
        Some(_) => (Source::Endpoint, Source::Silence),
        None => (Source::Silence, Source::Endpoint),
    };
    vec![(Source::Mic(mic), "mic"), (call, "call"), (local, "local")]
}

/// Whether this Windows can capture one app's audio on its own (process loopback, Windows 10 2004+). It can't on
/// older builds; then the call and the rest of the computer's audio are one source.
fn separable() -> bool {
    let me = Source::Process {
        pid: std::process::id(),
        include: true,
    };
    open_source(&me)
        .inspect_err(|e| eprintln!("app audio can't be captured on its own: {e}"))
        .is_ok()
}

/// What a capture build was made for, to tell when the next one is due.
struct Built {
    capture: Option<String>,
    render: Option<String>,
    meeting: Option<u32>,
}

/// Stops the threads of the last build (if any), publishes what they wrote, and starts the next set.
fn build(
    rec: &Arc<Recorder>,
    run: &mut Option<Run>,
    out: &Path,
    why: &str,
    mic: Option<String>,
    meeting: Option<(&str, u32)>,
) -> Built {
    if let Some(r) = run.take() {
        r.stop();
    }
    rec.finish_all();
    FAILED.lock().unwrap().clear(); // the sources that fail again report it again
    flag(CAPTURE_ERROR_FLAG, None);
    println!("starting capture: {why}");
    // probed at each build: one failed probe must not merge call and computer audio for the whole run
    let separable = separable();
    // only with a meeting is there a call to keep apart from the rest
    flag(
        NOT_SEPARATED_FLAG,
        (!separable && meeting.is_some()).then_some(""),
    );
    *run = Some(Run::start(rec, sources(meeting, separable, mic)));
    println!("recording to {}", out.display());
    Built {
        capture: default_id(Direction::Capture),
        render: default_id(Direction::Render),
        meeting: meeting.map(|m| m.1),
    }
}

pub(crate) fn main() {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "chunks".into()));
    if let Err(e) = fs::create_dir_all(out.join(".partial")) {
        eprintln!("{}", CaptureError::ChunkDir(&out.display().to_string(), e));
        exit(1);
    }
    publish_partials(&out);
    if let Err(e) = initialize_mta().ok() {
        eprintln!("COM did not start, so no device can be listed: {e}");
    }
    let cuts = Arc::new(Mutex::new(cut::Cuts::new()));
    let rec = Recorder::new(&out, &cuts);
    flag(FALLBACK_FLAG, None);
    let mut meeting = mic::meeting();
    let mut run = None;
    let mut built = build(&rec, &mut run, &out, "start", None, meeting);
    let mut mic_id: Option<String> = None; // the fallback mic, once the default input stayed silent
    let mut retried = false; // the mic was restarted for this silent spell
    let mut tick = 0u32;
    let mut last = Instant::now();
    let mut wall = SystemTime::now();
    // The loop wakes every 200 ms for a stop request, and checks everything else every 2 s. It rebuilds the
    // capture when the default devices change, the meeting app changes (checked every 10 s), the clock jumps (sleep or
    // wake), or the mic stays silent. A failed source retries on its own.
    loop {
        sleep(Duration::from_millis(200));
        if Path::new(STOP).exists() {
            if let Some(r) = run.take() {
                r.stop();
            }
            rec.finish_all();
            for f in [
                SILENT_FLAG,
                FALLBACK_FLAG,
                CAPTURE_ERROR_FLAG,
                NOT_SEPARATED_FLAG,
            ] {
                flag(f, None);
            }
            let _ = fs::remove_file(STOP);
            exit(0);
        }
        if last.elapsed() < Duration::from_secs(2) {
            continue;
        }
        last = Instant::now();
        tick += 1;
        if checkout_gone(&out) {
            eprintln!(
                "chunk dir {} is gone (checkout deleted?): exiting",
                out.display()
            );
            exit(0);
        }
        let jumped = SystemTime::now()
            .duration_since(wall)
            .is_ok_and(|d| d > Duration::from_secs(12));
        wall = SystemTime::now();
        if tick.is_multiple_of(5) {
            meeting = mic::meeting();
        }
        let input_changed = default_id(Direction::Capture) != built.capture;
        let output_changed = default_id(Direction::Render) != built.render;
        // a failed mic is not a silent one: its own thread retries it
        let silence = if failing("mic") {
            Duration::ZERO
        } else {
            rec.mic_silence()
        };
        let mut why: Option<String> = None;
        if input_changed {
            mic_id = None; // the user picked another input: use it
            flag(FALLBACK_FLAG, None);
            why = Some("default input changed".into());
        } else if mic_id.is_some() && failing("mic") {
            mic_id = None; // the fallback mic is gone: back to the default input
            flag(FALLBACK_FLAG, None);
            why = Some("the fallback mic failed".into());
        } else if silence < Duration::from_secs(30) {
            retried = false;
            flag(SILENT_FLAG, None);
        } else if !retried {
            retried = true;
            why = Some("mic delivered only silence for 30s".into());
        } else if silence > Duration::from_secs(60)
            && mic_id.is_none()
            && let Some((id, name)) =
                array_mic().filter(|(id, _)| Some(id) != built.capture.as_ref())
        {
            flag(
                FALLBACK_FLAG,
                Some(&format!("{name}\n{}", input_name(None))),
            );
            mic_id = Some(id);
            rec.reset_silence(); // judge the new mic on its own
            why = Some(format!("switching to {name}"));
        } else if silence > Duration::from_secs(60) {
            flag(SILENT_FLAG, Some(&input_name(mic_id.as_deref())));
        }
        let meeting_changed = meeting.map(|m| m.1) != built.meeting;
        if why.is_none() {
            why = if output_changed {
                Some("default output changed".into())
            } else if jumped {
                Some("woke from sleep".into())
            } else if meeting_changed {
                Some("meeting app changed".into())
            } else if run.as_ref().is_some_and(Run::dead) {
                Some("a capture thread stopped".into())
            } else {
                None
            };
        }
        if let Some(why) = why {
            built = build(&rec, &mut run, &out, &why, mic_id.clone(), meeting);
        }
    }
}
