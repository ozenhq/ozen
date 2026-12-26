//! The WAV chunks a recorder writes: one file per source per chunk, `<epoch ms>-<tag>.wav`, in .partial until its
//! chunk ends, then moved to the chunk dir. cut.rs ends every source's chunk together, at a pause.
use super::cut;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CHUNK: Duration = Duration::from_secs(31); // silence, then talk; if the sources that decide the cut went quiet for good
pub const STOP: &str = ".rec-stop"; // ozen writes it to ask the Windows recorder to stop
// Flags in the working directory that `ozen health` turns into menu bar warnings.
pub const SILENT_FLAG: &str = "mic-silent";
pub const FALLBACK_FLAG: &str = "mic-fallback";
pub const NO_DISPLAY_FLAG: &str = "no-display";
pub const CAPTURE_ERROR_FLAG: &str = "capture-error"; // a rebuild failed; holds the error while retrying
pub const NOT_SEPARATED_FLAG: &str = "not-separated"; // Windows: call and computer audio can't be told apart

type Wav = hound::WavWriter<BufWriter<File>>;

struct Chunk {
    wav: Wav,
    path: PathBuf,
    start: Instant,
    number: u64, // cut::Cuts::chunk when it started
}

struct State {
    files: HashMap<&'static str, Chunk>,
    last_mic: Instant, // the mic delivers buffers continuously (silence too), so a gap means it died
    last_mic_sound: Instant, // a real mic always has a noise floor; all-zero samples mean a dead input (e.g. AirPods)
    stopped: bool, // capture stopped by itself (display slept/locked, interrupted); the loop rebuilds
}

pub struct Recorder {
    pub out: PathBuf,
    tmp: PathBuf,
    state: Mutex<State>,
    cuts: Arc<Mutex<cut::Cuts>>, // shared: every source ends its chunks together
    clock: Instant,
}

impl Recorder {
    pub fn new(out: &Path, cuts: &Arc<Mutex<cut::Cuts>>) -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Recorder {
            out: out.to_path_buf(),
            tmp: out.join(".partial"),
            state: Mutex::new(State {
                files: HashMap::new(),
                last_mic: now,
                last_mic_sound: now,
                stopped: false,
            }),
            cuts: cuts.clone(),
            clock: now,
        })
    }

    /// Captured audio for `tag` ("call", "local" or "mic"): one buffer, or one per channel, interleaved here.
    pub fn write(
        &self,
        tag: &'static str,
        buffers: &[&[u8]],
        rate: u32,
        channels: u16,
        float: bool,
        bits: u16,
    ) {
        if tag == "mic" {
            self.state.lock().unwrap().last_mic = Instant::now();
        }
        self.put(tag, buffers, rate, channels, float, bits);
    }

    /// `frames` of silence for `tag`, to keep its chunk and the cuts going. Not mic audio: the mic clocks don't move.
    pub fn fill(&self, tag: &'static str, frames: usize, rate: u32) {
        if frames > 0 {
            let zeros = vec![0u8; frames * 4];
            self.put(tag, &[&zeros], rate, 1, true, 32);
        }
    }

    fn put(
        &self,
        tag: &'static str,
        buffers: &[&[u8]],
        rate: u32,
        channels: u16,
        float: bool,
        bits: u16,
    ) {
        let number = {
            let mut cuts = self.cuts.lock().unwrap();
            if tag != "local" {
                let loudest = buffers.iter().map(|b| cut::level(b, float));
                let now = self.clock.elapsed().as_secs_f64();
                cuts.hear(tag == "mic", loudest.fold(0.0, f32::max), now);
            }
            cuts.chunk
        };
        let mut st = self.state.lock().unwrap();
        if tag == "mic" && buffers.iter().any(|b| b.iter().any(|&x| x != 0)) {
            st.last_mic_sound = Instant::now();
        }
        if st
            .files
            .get(tag)
            .is_some_and(|c| c.number != number || c.start.elapsed() >= CHUNK)
        {
            self.finish(&mut st, tag);
        }
        if !st.files.contains_key(tag) {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let path = self.tmp.join(format!("{ms}-{tag}.wav"));
            let spec = hound::WavSpec {
                channels,
                sample_rate: rate,
                bits_per_sample: bits,
                sample_format: if float {
                    hound::SampleFormat::Float
                } else {
                    hound::SampleFormat::Int
                },
            };
            let Ok(wav) = hound::WavWriter::create(&path, spec) else {
                return;
            };
            st.files.insert(
                tag,
                Chunk {
                    wav,
                    path,
                    start: Instant::now(),
                    number,
                },
            );
        }
        let wav = &mut st.files.get_mut(tag).unwrap().wav;
        // One buffer = mono or interleaved; several = one per channel, interleaved here.
        let width = (bits / 8) as usize;
        let frames = buffers.iter().map(|b| b.len() / width).min().unwrap_or(0);
        for i in 0..frames {
            for b in buffers {
                let s = &b[i * width..(i + 1) * width];
                let _ = if float {
                    wav.write_sample(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
                } else {
                    wav.write_sample(i16::from_le_bytes([s[0], s[1]]))
                };
            }
        }
    }

    // Finalizing the WAV writes its header; then publish it atomically.
    fn finish(&self, st: &mut State, tag: &str) {
        if let Some(c) = st.files.remove(tag)
            && c.wav.finalize().is_ok()
        {
            let _ = fs::rename(&c.path, self.out.join(c.path.file_name().unwrap()));
        }
    }

    pub fn finish_all(&self) {
        let mut st = self.state.lock().unwrap();
        let tags: Vec<&'static str> = st.files.keys().copied().collect();
        for t in tags {
            self.finish(&mut st, t);
        }
    }

    pub fn mic_age(&self) -> Duration {
        self.state.lock().unwrap().last_mic.elapsed()
    }
    pub fn mic_silence(&self) -> Duration {
        self.state.lock().unwrap().last_mic_sound.elapsed()
    }
    pub fn reset_mic(&self) {
        self.state.lock().unwrap().last_mic = Instant::now();
    }
    pub fn reset_silence(&self) {
        self.state.lock().unwrap().last_mic_sound = Instant::now();
    }
    pub fn is_stopped(&self) -> bool {
        self.state.lock().unwrap().stopped
    }
    pub fn set_stopped(&self) {
        self.state.lock().unwrap().stopped = true;
    }
    pub fn clear_stopped(&self) {
        self.state.lock().unwrap().stopped = false;
    }
}

/// Zero frames a source needs so its audio keeps up with the wall clock. A source that delivers nothing (loopback
/// with nothing playing, a dead device) gets zeros; a steady one never does.
#[derive(Default)]
pub struct Pace {
    written: u64,
}

impl Pace {
    /// Zero frames to write now, `elapsed` after the source started. Lag up to 200 ms is allowed before filling.
    pub fn silence_due(&mut self, elapsed: Duration, rate: u32) -> usize {
        let slack = u64::from(rate) / 5;
        let expected = (elapsed.as_secs_f64() * f64::from(rate)) as u64;
        if expected <= self.written + slack {
            return 0;
        }
        let n = expected - self.written - slack;
        self.written += n;
        // A gap this long is sleep, not a quiet source: skip it rather than write it (hours would not fit a WAV).
        if n > u64::from(rate) * 5 {
            return 0;
        }
        n as usize
    }

    pub fn wrote(&mut self, frames: usize) {
        self.written += frames as u64;
    }
}

/// Writes the flag file `name` with `contents`, or removes it when None.
pub fn flag(name: &str, contents: Option<&str>) {
    match contents {
        Some(c) => {
            let _ = fs::write(name, c);
        }
        None => {
            let _ = fs::remove_file(name);
        }
    }
}

/// A recorder killed hard leaves its in-progress chunks in .partial. ffmpeg (the transcriber's loader)
/// reads them in full without the final header sizes, so publish them instead of losing that audio.
/// One killed before its first 8KB write-buffer flush is empty (under ~20ms of audio, header included):
/// ffmpeg can't open it and the transcriber logged it as a failed chunk, so drop it instead.
pub fn publish_partials(out: &Path) {
    for e in fs::read_dir(out.join(".partial"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.metadata().is_ok_and(|m| m.len() == 0) {
            let _ = fs::remove_file(e.path());
        } else {
            let _ = fs::rename(e.path(), out.join(e.file_name()));
        }
    }
}

/// The checkout was deleted under a running recorder (a removed worktree): chunks would go nowhere and no `ozen`
/// command could find or stop it (they match by checkout). Only "not found": a flaky volume's I/O error isn't.
pub fn checkout_gone(out: &Path) -> bool {
    fs::metadata(out.join(".partial")).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

#[cfg(test)]
#[path = "chunks_tests.rs"]
mod tests;
