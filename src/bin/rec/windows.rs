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
use std::collections::VecDeque;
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

/// A failed source is reported and marks the recorder stopped, so the main loop rebuilds. Mic access that is off
/// gets a message that says what to change.
fn fail(tag: &str, rec: &Recorder, e: &WasapiError) {
    let text = e.to_string();
    let msg = if tag == "mic" && text.contains("0x80070005") {
        MIC_DENIED.to_string()
    } else {
        text
    };
    eprintln!("{tag} capture failed: {msg}");
    flag(CAPTURE_ERROR_FLAG, Some(&msg));
    rec.set_stopped();
}

/// One source's thread. It keeps filling silence after a failure, until the main loop stops it.
fn capture(src: Source, tag: &'static str, rec: Arc<Recorder>, stop: Arc<AtomicBool>) {
    let _ = initialize_mta();
    let start = Instant::now();
    let mut pace = Pace::default();
    let mut open = match open_source(&src) {
        Ok(o) => o,
        Err(e) => {
            fail(tag, &rec, &e);
            None
        }
    };
    while !stop.load(Ordering::Relaxed) {
        if let Some(e) = open
            .as_ref()
            .and_then(|o| pump(o, &rec, tag, &mut pace).err())
        {
            fail(tag, &rec, &e);
            open = None;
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
            let _ = t.join();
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
        .unwrap_or_default()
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
    matches!(open_source(&me), Ok(Some(_)))
}

/// What a capture build was made for, to tell when the next one is due.
struct Built {
    at: Instant,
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
    rec.clear_stopped();
    rec.reset_mic();
    flag(CAPTURE_ERROR_FLAG, None); // the sources that fail again set it again
    println!("starting capture: {why}");
    *run = Some(Run::start(rec, sources(meeting, separable, mic)));
    println!("recording to {}", out.display());
    Built {
        at: Instant::now(),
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
    // capture when the default devices change, a source fails (at most every 10 s), the meeting app changes (checked
    // every 10 s), the clock jumps (sleep or wake), or the mic stays silent.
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
        let input_changed = default_id(Direction::Capture) != built.capture
            || default_id(Direction::Render) != built.render;
        let silence = rec.mic_silence();
        let mut why: Option<String> = None;
        if input_changed {
            mic_id = None; // the user picked another input: use it
            flag(FALLBACK_FLAG, None);
            why = Some("default device changed".into());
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
            why = if jumped {
                Some("woke from sleep".into())
            } else if meeting_changed {
                Some("meeting app changed".into())
            } else if rec.is_stopped() && built.at.elapsed() >= Duration::from_secs(10) {
                Some("retrying a failed capture".into())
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
