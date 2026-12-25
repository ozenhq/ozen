//! The Windows recorder (`rec.exe`). Three WASAPI sources become WAV chunks through chunks.rs, as on macOS:
//! call = the meeting app's audio, local = all other computer audio, mic = the microphone. Each source has a thread
//! that writes what it gets and fills silence while it gets nothing, so every chunk keeps its time.
#[allow(dead_code)] // the macOS recorder uses the rest
mod chunks;
mod cut;
#[path = "../../meeting_apps.rs"]
mod meeting_apps;
#[path = "../../mic.rs"]
mod mic;

use chunks::{
    CAPTURE_ERROR_FLAG, FALLBACK_FLAG, NOT_SEPARATED_FLAG, Pace, Recorder, SILENT_FLAG, STOP,
    checkout_gone, flag, publish_partials,
};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant, SystemTime};
use wasapi::{
    AudioCaptureClient, AudioClient, Device, DeviceEnumerator, Direction, Handle, SampleType,
    StreamMode, WasapiError, WaveFormat, initialize_mta,
};

const RATE: u32 = 48000;
const ACCESS_DENIED: u32 = 0x8007_0005;
const MIC_DENIED: &str =
    "microphone access is off: allow it in Settings > Privacy & security > Microphone";

/// What a source captures. `Silence` opens nothing: it writes zeros, paced by the wall clock.
enum Source {
    Mic(Option<String>),                 // device id; None = the default input
    Endpoint,                            // the default output, as loopback: what is played
    Process { pid: u32, include: bool }, // one app's audio (its whole tree when include), or all but that app's
    Silence,
}

/// An open capture stream.
struct Open {
    _client: AudioClient, // keeps the stream alive: releasing it stops the capture
    capture: AudioCaptureClient,
    _event: Handle, // the stream signals it; we poll instead, but it must stay open
}

fn open_source(src: &Source) -> Result<Option<Open>, WasapiError> {
    let mut client = match src {
        Source::Silence => return Ok(None),
        Source::Process { pid, include } => {
            AudioClient::new_application_loopback_client(*pid, *include)?
        }
        Source::Endpoint => DeviceEnumerator::new()?
            .get_default_device(Direction::Render)?
            .get_iaudioclient()?,
        Source::Mic(id) => {
            let en = DeviceEnumerator::new()?;
            let dev = match id {
                Some(id) => en.get_device(id)?,
                None => en.get_default_device(Direction::Capture)?,
            };
            dev.get_iaudioclient()?
        }
    };
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 1, None);
    // Event mode is what app loopback is known to work with. One loop still polls every source: a loopback that
    // stays silent signals nothing.
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 2_000_000,
    };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let capture = client.get_audiocaptureclient()?;
    let event = client.set_get_eventhandle()?;
    client.start_stream()?;
    Ok(Some(Open {
        _client: client,
        capture,
        _event: event,
    }))
}

/// Writes what the stream delivered since the last call.
fn pump(o: &Open, rec: &Recorder, tag: &'static str, pace: &mut Pace) -> Result<(), WasapiError> {
    let mut q = VecDeque::new();
    while o.capture.get_next_packet_size()?.unwrap_or(0) > 0 {
        o.capture.read_from_device_to_deque(&mut q)?;
    }
    let bytes = Vec::from(q);
    if !bytes.is_empty() {
        rec.write(tag, &[&bytes], RATE, 1, true, 32);
        pace.wrote(bytes.len() / 4);
    }
    Ok(())
}

/// The sources that are failing now, by tag. The `capture-error` flag holds a line for each, so one source's error
/// never hides another's.
static FAILED: Mutex<BTreeMap<&str, String>> = Mutex::new(BTreeMap::new());
const RETRY: Duration = Duration::from_secs(10);

/// Sets or clears `tag`'s error and rewrites the flag.
fn report(tag: &'static str, error: Option<String>) {
    let mut failed = FAILED.lock().unwrap();
    match error {
        Some(e) => failed.insert(tag, e),
        None => failed.remove(tag),
    };
    let text = failed.values().cloned().collect::<Vec<_>>().join("; ");
    flag(
        CAPTURE_ERROR_FLAG,
        (!text.is_empty()).then_some(text.as_str()),
    );
}

fn failing(tag: &str) -> bool {
    FAILED.lock().unwrap().contains_key(tag)
}

/// Reports a failed source. Mic access that is off gets a message that says what to change.
fn fail(tag: &'static str, e: &WasapiError) {
    let denied = matches!(e, WasapiError::Windows(w) if w.code().0 as u32 == ACCESS_DENIED);
    let msg = if tag == "mic" && denied {
        MIC_DENIED.to_string()
    } else {
        format!("{tag} audio: {e}")
    };
    eprintln!("{tag} capture failed: {msg}");
    report(tag, Some(msg));
}

fn open_or_report(src: &Source, tag: &'static str) -> Option<Open> {
    match open_source(src) {
        Ok(open) => {
            report(tag, None);
            open
        }
        Err(e) => {
            fail(tag, &e);
            None
        }
    }
}

/// One source's thread. After a failure it fills silence and reopens its own stream every 10 s, so the other
/// sources go on undisturbed.
fn capture(src: Source, tag: &'static str, rec: Arc<Recorder>, stop: Arc<AtomicBool>) {
    if let Err(e) = initialize_mta().ok() {
        eprintln!("{tag} capture: COM did not start: {e}");
    }
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut open = open_or_report(&src, tag);
    let mut tried = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if open.is_none() && !matches!(src, Source::Silence) && tried.elapsed() >= RETRY {
            tried = Instant::now();
            open = open_or_report(&src, tag);
        }
        if let Some(e) = open
            .as_ref()
            .and_then(|o| pump(o, &rec, tag, &mut pace).err())
        {
            fail(tag, &e);
            open = None;
            tried = Instant::now();
        }
        rec.fill(tag, pace.silence_due(start.elapsed(), RATE), RATE);
        sleep(Duration::from_millis(20));
    }
}

/// The threads of one capture build. `stop` ends them; they are joined before the next build.
struct Run {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Run {
    fn start(rec: &Arc<Recorder>, sources: Vec<(Source, &'static str)>) -> Run {
        let stop = Arc::new(AtomicBool::new(false));
        let threads = sources
            .into_iter()
            .map(|(src, tag)| {
                let (rec, stop) = (rec.clone(), stop.clone());
                spawn(move || capture(src, tag, rec, stop))
            })
            .collect();
        Run { stop, threads }
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads {
            if t.join().is_err() {
                eprintln!("a capture thread panicked");
            }
        }
    }
}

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

fn default_device(dir: Direction) -> Option<Device> {
    DeviceEnumerator::new().ok()?.get_default_device(dir).ok()
}

fn default_id(dir: Direction) -> Option<String> {
    default_device(dir)?.get_id().ok()
}

/// The friendly name of the input `id`, or of the default input when `id` is None.
fn input_name(id: Option<&str>) -> String {
    let dev = match id {
        Some(id) => DeviceEnumerator::new()
            .ok()
            .and_then(|e| e.get_device(id).ok()),
        None => default_device(Direction::Capture),
    };
    dev.and_then(|d| d.get_friendlyname().ok())
        .unwrap_or_else(|| "the input device".into())
}

/// The first input named like the Windows microphone array (the built-in mic on most laptops): (id, name).
fn array_mic() -> Option<(String, String)> {
    let devices = DeviceEnumerator::new()
        .ok()?
        .get_device_collection(Direction::Capture)
        .ok()?;
    for i in 0..devices.get_nbr_devices().ok()? {
        let Ok(d) = devices.get_device_at_index(i) else {
            continue;
        };
        if let Ok(name) = d.get_friendlyname()
            && name.contains("Microphone Array")
        {
            return Some((d.get_id().ok()?, name));
        }
    }
    None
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
    separable: bool,
) -> Built {
    if let Some(r) = run.take() {
        r.stop();
    }
    rec.finish_all();
    FAILED.lock().unwrap().clear(); // the sources that fail again report it again
    flag(CAPTURE_ERROR_FLAG, None);
    println!("starting capture: {why}");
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
    fs::create_dir_all(out.join(".partial")).expect("create chunk dir");
    publish_partials(&out);
    let _ = initialize_mta();
    let cuts = Arc::new(Mutex::new(cut::Cuts::new()));
    let rec = Recorder::new(&out, &cuts);
    let separable = separable();
    flag(NOT_SEPARATED_FLAG, (!separable).then_some(""));
    flag(FALLBACK_FLAG, None);
    let mut meeting = mic::meeting();
    let mut run = None;
    let mut built = build(&rec, &mut run, &out, "start", None, meeting, separable);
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
            } else {
                None
            };
        }
        if let Some(why) = why {
            built = build(
                &rec,
                &mut run,
                &out,
                &why,
                mic_id.clone(),
                meeting,
                separable,
            );
        }
    }
}
