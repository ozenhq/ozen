//! The Windows recorder's capture streams: one thread per source, which writes what it gets as chunks, fills silence
//! while it gets nothing, and reopens its own stream after a failure.
use super::chunks::{CAPTURE_ERROR_FLAG, Pace, Recorder, flag};
use super::error::CaptureError;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant};
use wasapi::{
    AudioCaptureClient, AudioClient, DeviceEnumerator, Direction, Handle, SampleType, StreamMode,
    WasapiError, WaveFormat, initialize_mta,
};

const RATE: u32 = 48000;
const ACCESS_DENIED: u32 = 0x8007_0005;

/// What a source captures. `Silence` opens nothing: it writes zeros, paced by the wall clock.
pub enum Source {
    Mic(Option<String>),                 // device id; None = the default input
    Endpoint,                            // the default output, as loopback: what is played
    Process { pid: u32, include: bool }, // one app's audio (its whole tree when include), or all but that app's
    Silence,
}

/// An open capture stream.
pub struct Open {
    _client: AudioClient, // keeps the stream alive: releasing it stops the capture
    capture: AudioCaptureClient,
    _event: Handle, // the stream signals it; we poll instead, but it must stay open
}

pub fn open_source(src: &Source) -> Result<Option<Open>, WasapiError> {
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
pub static FAILED: Mutex<BTreeMap<&str, String>> = Mutex::new(BTreeMap::new());
const RETRY: Duration = Duration::from_secs(10);

/// Sets or clears `tag`'s error and rewrites the flag.
fn report(tag: &'static str, error: Option<String>) {
    let mut failed = FAILED.lock().unwrap();
    match error {
        Some(e) => {
            // once per new reason: a broken source is retried every 10 s
            if failed.get(tag) != Some(&e) {
                eprintln!("{tag} capture failed: {e}");
            }
            failed.insert(tag, e);
        }
        None => {
            if failed.remove(tag).is_some() {
                println!("{tag} capture works again");
            }
        }
    }
    let text = failed.values().cloned().collect::<Vec<_>>().join("; ");
    flag(
        CAPTURE_ERROR_FLAG,
        (!text.is_empty()).then_some(text.as_str()),
    );
}

pub fn failing(tag: &str) -> bool {
    FAILED.lock().unwrap().contains_key(tag)
}

/// Reports a failed source. Mic access that is off gets a message that says what to change.
fn fail(tag: &'static str, e: &WasapiError) {
    let denied = matches!(e, WasapiError::Windows(w) if w.code().0 as u32 == ACCESS_DENIED);
    let msg = if tag == "mic" && denied {
        CaptureError::MicDenied.to_string()
    } else {
        CaptureError::Source(tag, e.to_string()).to_string()
    };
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
pub struct Run {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Run {
    pub fn start(rec: &Arc<Recorder>, sources: Vec<(Source, &'static str)>) -> Run {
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

    pub fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads {
            if t.join().is_err() {
                eprintln!("a capture thread panicked");
            }
        }
    }

    /// A thread that ended by itself: its source records nothing until the next build.
    pub fn dead(&self) -> bool {
        self.threads.iter().any(JoinHandle::is_finished)
    }
}
