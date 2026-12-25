//! Captures three audio sources via ScreenCaptureKit, as WAV chunks <epoch_ms>-<tag>.wav that end at a pause (cut.rs),
//! 15s at most:
//!   call  = meeting apps only (the other participants), transcribed
//!   mic   = your microphone, transcribed unless it is just echo of call/local audio
//!   local = every other app (e.g. a video, `say`), used only for echo detection. Speak Selection's
//!           system voice isn't captured by ScreenCaptureKit, so it isn't here.
#[allow(dead_code)] // Pace, fill and STOP are the Windows recorder's
mod chunks;
mod cut;

use chunks::{
    CAPTURE_ERROR_FLAG, FALLBACK_FLAG, NO_DISPLAY_FLAG, Recorder, SILENT_FLAG, checkout_gone, flag,
    publish_partials,
};
use screencapturekit::error::SCStreamErrorCode;
use screencapturekit::prelude::*;
use screencapturekit::stream::delegate_trait::SCStreamDelegateTrait;
use std::fs;
use std::path::PathBuf;
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

const MEETING_APPS: [&str; 7] = [
    "us.zoom.xos",
    "com.google.Chrome",
    "com.microsoft.teams2",
    "com.microsoft.teams",
    "com.tinyspeck.slackmacgap",
    "com.apple.FaceTime",
    "com.hnc.Discord",
];
// ponytail: CoreAudio's UID for the Mac's own mic; a Mac without one just never falls back.
const BUILT_IN_MIC: &str = "BuiltInMicrophoneDevice";

/// Hands one ScreenCaptureKit buffer to the recorder. Only 32-bit float and 16-bit samples are worth guessing at.
fn write_sample(rec: &Recorder, sample: &CMSampleBuffer, tag: &'static str) {
    let Some(fd) = sample.format_description() else {
        return;
    };
    let (Some(rate), Some(channels)) = (fd.audio_sample_rate(), fd.audio_channel_count()) else {
        return;
    };
    let Ok(list) = sample.audio_buffer_list() else {
        return;
    };
    let buffers: Vec<&[u8]> = list
        .iter()
        .map(screencapturekit::AudioBuffer::data)
        .collect();
    let float = fd.audio_is_float();
    let bits = fd.audio_bits_per_channel().unwrap_or(32) as u16;
    if !(float && bits == 32 || !float && bits == 16) {
        return; // ScreenCaptureKit delivers 32-bit float; anything else isn't worth guessing at
    }
    rec.write(tag, &buffers, rate as u32, channels as u16, float, bits);
}

/// One stream's audio, written under `.1`: "call", "local", or "mic" for the microphone.
struct Output(Arc<Recorder>, &'static str);

impl SCStreamOutputTrait for Output {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, of_type: SCStreamOutputType) {
        if matches!(of_type, SCStreamOutputType::Microphone) {
            self.0.reset_mic(); // the mic is alive, even when its buffer is not one we write
        }
        if !matches!(of_type, SCStreamOutputType::Screen) {
            write_sample(&self.0, &sample, self.1);
        }
    }
}

struct Delegate(Arc<Recorder>);

impl SCStreamDelegateTrait for Delegate {
    fn did_stop_with_error(&self, error: SCError) {
        eprintln!("stream stopped: {error}");
        self.0.set_stopped();
    }
}

enum StartError {
    NoDisplay, // screen asleep or locked: wait for it rather than exit
    Other(SCError),
}

fn filters() -> Result<(SCContentFilter, SCContentFilter), StartError> {
    let content = SCShareableContent::get().map_err(StartError::Other)?;
    let display = content
        .displays()
        .into_iter()
        .next()
        .ok_or(StartError::NoDisplay)?;
    let apps = content.applications();
    let meeting: Vec<&SCRunningApplication> = apps
        .iter()
        .filter(|a| MEETING_APPS.contains(&a.bundle_identifier().as_str()))
        .collect();
    let build = |b: screencapturekit::stream::content_filter::SCContentFilterBuilder| {
        b.build().map_err(StartError::Other)
    };
    Ok((
        build(
            SCContentFilter::create()
                .with_display(&display)
                .with_including_applications(&meeting, &[]),
        )?,
        build(
            SCContentFilter::create()
                .with_display(&display)
                .with_excluding_applications(&meeting, &[]),
        )?,
    ))
}

fn config(mic: Option<&Option<String>>) -> Result<SCStreamConfiguration, SCError> {
    let mut cfg = SCStreamConfiguration::new()
        .with_captures_audio(true)
        .with_excludes_current_process_audio(true)
        .with_sample_rate(48000)
        .with_channel_count(1)
        .with_width(2)
        .with_height(2)
        .with_minimum_frame_interval(&CMTime::new(1, 1));
    if let Some(device) = mic {
        cfg = cfg.with_captures_microphone(true)?;
        if let Some(id) = device {
            cfg = cfg.with_microphone_capture_device_id(id)?;
        }
    }
    Ok(cfg)
}

struct Capture {
    call: Arc<Recorder>,
    local: Arc<Recorder>,
    streams: Vec<SCStream>,
    mic_device: Option<String>, // None = the default input; the built-in mic while the default is silent
}

impl Capture {
    /// (Re)build both streams on the current displays, meeting apps and input. Ok(false) = no display yet.
    fn start(&mut self, why: &str) -> Result<bool, SCError> {
        println!("starting capture: {why}");
        for s in self.streams.drain(..) {
            let _ = s.stop_capture();
        }
        self.call.finish_all();
        self.local.finish_all();
        let (call_filter, local_filter) = match filters() {
            Ok(f) => f,
            Err(StartError::NoDisplay) => {
                flag(NO_DISPLAY_FLAG, Some(""));
                return Ok(false);
            }
            Err(StartError::Other(e)) => return Err(e),
        };
        let mut call = SCStream::new_with_delegate(
            &call_filter,
            &config(Some(&self.mic_device))?,
            Delegate(self.call.clone()),
        )?;
        call.add_output_handler(Output(self.call.clone(), "call"), SCStreamOutputType::Audio)?;
        call.add_output_handler(
            Output(self.call.clone(), "mic"),
            SCStreamOutputType::Microphone,
        )?;
        let mut local = SCStream::new_with_delegate(
            &local_filter,
            &config(None)?,
            Delegate(self.local.clone()),
        )?;
        local.add_output_handler(
            Output(self.local.clone(), "local"),
            SCStreamOutputType::Audio,
        )?;
        call.start_capture()?;
        local.start_capture()?;
        self.streams = vec![call, local];
        self.call.clear_stopped();
        self.local.clear_stopped();
        self.call.reset_mic();
        flag(NO_DISPLAY_FLAG, None);
        flag(CAPTURE_ERROR_FLAG, None);
        println!("recording to {}", self.call.out.display());
        Ok(true)
    }

    fn refresh_filters(&self) {
        if let (Ok((call, local)), [c, l]) = (filters(), self.streams.as_slice()) {
            let _ = c.update_content_filter(&call);
            let _ = l.update_content_filter(&local);
        }
    }
}

/// Whether a failed capture rebuild is worth retrying. A missing permission or entitlement never fixes itself;
/// everything else (audio not ready after wake, a mic that vanished, an interrupted service) usually does.
fn retryable(e: &SCError) -> bool {
    !matches!(
        e.stream_error_code(),
        Some(SCStreamErrorCode::UserDeclined | SCStreamErrorCode::MissingEntitlements)
    )
}

/// A missing permission ends the recorder; `ozen health` recognizes that case by its text.
fn fatal(e: SCError) -> ! {
    if e.stream_error_code() == Some(SCStreamErrorCode::UserDeclined) {
        eprintln!("recording permission missing: declined TCCs ({e})");
    } else {
        eprintln!("capture failed: {e}");
    }
    exit(1);
}

pub(crate) fn main() {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "chunks".into()));
    fs::create_dir_all(out.join(".partial")).expect("create chunk dir");
    publish_partials(&out);
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(sig, stop.clone()).expect("signal handler");
    }
    flag(FALLBACK_FLAG, None);
    let cuts = Arc::new(Mutex::new(cut::Cuts::new()));
    let mut cap = Capture {
        call: Recorder::new(&out, &cuts),
        local: Recorder::new(&out, &cuts),
        streams: vec![],
        mic_device: None,
    };
    let mut live = cap.start("start").unwrap_or_else(|e| fatal(e));

    // Meeting apps opened after start must join the call filter, so refresh the filters periodically.
    // If the mic stops delivering (its device disappeared, e.g. AirPods/iPhone mic) or capture stopped, rebuild.
    // A mic that delivers only zeros gets one restart per silent spell; if that doesn't bring it back, recording
    // falls back to the built-in mic until the default input changes. With no working mic to fall back to, the
    // mic-silent flag asks the user to check the input device.
    let mut retried_silence = false;
    let mut silent_default: Option<String> = None; // id of the default input we fell back from
    let mut tick = 0u32;
    let mut last_tick = Instant::now();
    loop {
        // Short sleeps so pause/stop (SIGINT) flush and exit promptly; the checks run every 2s.
        sleep(Duration::from_millis(200));
        if stop.load(Ordering::Relaxed) {
            cap.call.finish_all();
            cap.local.finish_all();
            flag(NO_DISPLAY_FLAG, None);
            flag(CAPTURE_ERROR_FLAG, None);
            exit(0);
        }
        if last_tick.elapsed() < Duration::from_secs(2) {
            continue;
        }
        last_tick = Instant::now();
        tick += 1;
        if checkout_gone(&out) {
            eprintln!(
                "chunk dir {} is gone (checkout deleted?): exiting",
                out.display()
            );
            exit(0);
        }
        // Once recording has worked, a failed rebuild is usually transient (right after wake, "Stream failed to
        // start audio" while audio comes back), so retry it like a missing display instead of exiting and leaving
        // the meeting unrecorded. Only a missing permission is final.
        let restart = |cap: &mut Capture, why: &str| {
            cap.start(why).unwrap_or_else(|e| {
                if !retryable(&e) {
                    fatal(e);
                }
                eprintln!("capture failed, retrying: {e}");
                flag(CAPTURE_ERROR_FLAG, Some(&e.to_string()));
                false
            })
        };
        let stopped = cap.call.is_stopped() || cap.local.is_stopped();
        if !live || stopped {
            if tick.is_multiple_of(5) || stopped {
                live = restart(
                    &mut cap,
                    if live {
                        "capture stopped"
                    } else {
                        "retrying (no display, or the last start failed)"
                    },
                );
            }
            continue;
        }
        if cap.call.mic_age() > Duration::from_secs(30) {
            live = restart(&mut cap, "no mic audio for 30s");
            continue;
        }
        let default = AudioInputDevice::default_device();
        if cap.mic_device.is_some() && default.as_ref().map(|d| &d.id) != silent_default.as_ref() {
            cap.mic_device = None; // the user picked another input: use it
            flag(FALLBACK_FLAG, None);
            let name = default.as_ref().map_or("none", |d| d.name.as_str());
            live = restart(&mut cap, &format!("default input changed to {name}"));
            continue;
        }
        let silence = cap.call.mic_silence();
        let built_in = || {
            AudioInputDevice::list()
                .into_iter()
                .find(|d| d.id == BUILT_IN_MIC)
        };
        if silence < Duration::from_secs(30) {
            retried_silence = false;
            flag(SILENT_FLAG, None);
        } else if !retried_silence {
            retried_silence = true;
            live = restart(&mut cap, "mic delivered only silence for 30s");
            continue;
        } else if silence > Duration::from_secs(60)
            && cap.mic_device.is_none()
            && let Some(b) = built_in().filter(|b| default.as_ref().is_none_or(|d| d.id != b.id))
        {
            let from = default
                .as_ref()
                .map_or("the default input", |d| d.name.as_str())
                .to_string();
            cap.mic_device = Some(b.id.clone());
            silent_default = default.map(|d| d.id);
            flag(FALLBACK_FLAG, Some(&format!("{}\n{from}", b.name)));
            cap.call.reset_silence(); // judge the new mic on its own
            live = restart(
                &mut cap,
                &format!("{from} is silent, switching to {}", b.name),
            );
            continue;
        } else if silence > Duration::from_secs(60) {
            let using = if cap.mic_device.is_some() {
                built_in()
            } else {
                default
            };
            flag(
                SILENT_FLAG,
                Some(
                    using
                        .as_ref()
                        .map_or("the input device", |d| d.name.as_str()),
                ),
            );
        }
        if tick.is_multiple_of(5) {
            cap.refresh_filters();
        }
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
