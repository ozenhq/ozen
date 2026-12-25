use super::*;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ozen-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join(".partial")).unwrap();
    d
}

fn names(d: &Path) -> Vec<String> {
    fs::read_dir(d)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn chunks_wait_in_partial_then_move_out_as_float32_mono() {
    let out = dir("chunk-write");
    let rec = Recorder::new(&out, &Arc::new(Mutex::new(cut::Cuts::new())));
    let bytes: Vec<u8> = [0.5f32; 480].iter().flat_map(|s| s.to_le_bytes()).collect();
    rec.write("call", &[&bytes], 48000, 1, true, 32);
    assert_eq!(names(&out.join(".partial")).len(), 1);
    rec.finish_all();
    assert!(names(&out.join(".partial")).is_empty());
    let file = names(&out);
    let (ms, tag) = file[0].split_once('-').unwrap();
    assert!(ms.bytes().all(|b| b.is_ascii_digit()) && tag == "call.wav");
    let r = hound::WavReader::open(out.join(&file[0])).unwrap();
    let s = r.spec();
    assert_eq!(
        (s.sample_rate, s.channels, s.bits_per_sample),
        (48000, 1, 32)
    );
    assert!(matches!(s.sample_format, hound::SampleFormat::Float));
    assert_eq!(r.duration(), 480);
    fs::remove_dir_all(&out).unwrap();
}

#[test]
fn filled_silence_does_not_count_as_mic_audio() {
    let out = dir("chunk-fill");
    let rec = Recorder::new(&out, &Arc::new(Mutex::new(cut::Cuts::new())));
    std::thread::sleep(Duration::from_millis(30));
    rec.fill("mic", 480, 48000);
    assert!(rec.mic_age() >= Duration::from_millis(30));
    let zeros = [0u8; 480 * 4];
    rec.write("mic", &[&zeros], 48000, 1, true, 32);
    assert!(rec.mic_age() < Duration::from_millis(30)); // real buffers, even silent, refresh the mic clock
    assert!(rec.mic_silence() >= Duration::from_millis(30)); // all zeros never count as sound
    rec.finish_all();
    fs::remove_dir_all(&out).unwrap();
}

#[test]
fn pace_fills_gaps_and_not_steady_streams() {
    let mut p = Pace::default();
    for i in 1..=100u64 {
        // 480 frames every 10 ms is real time: never filled
        assert_eq!(p.silence_due(Duration::from_millis(10 * i), 48000), 0);
        p.wrote(480);
    }
    // the stream stops at 1 s: at 2 s, fill up to 200 ms behind the wall clock, once
    let now = Duration::from_secs(2);
    assert_eq!(p.silence_due(now, 48000), 96000 - 48000 - 9600);
    assert_eq!(p.silence_due(now, 48000), 0);
    // after a sleep the gap is skipped, and filling goes on from there
    assert_eq!(p.silence_due(Duration::from_secs(3600), 48000), 0);
    assert_eq!(p.silence_due(Duration::from_secs(3601), 48000), 48000);
}

#[test]
fn publishes_leftover_chunks_and_drops_empty_ones() {
    let out = std::env::temp_dir().join(format!("ozen-partials-{}", std::process::id()));
    fs::create_dir_all(out.join(".partial")).unwrap();
    fs::write(out.join(".partial/1-mic.wav"), b"RIFF....WAVE").unwrap();
    fs::write(out.join(".partial/2-call.wav"), b"").unwrap();
    publish_partials(&out);
    assert!(out.join("1-mic.wav").exists());
    assert!(!out.join("2-call.wav").exists() && !out.join(".partial/2-call.wav").exists());
    fs::remove_dir_all(&out).unwrap();
}

#[test]
fn notices_a_deleted_checkout() {
    let root = std::env::temp_dir().join(format!("ozen-gone-{}", std::process::id()));
    let out = root.join("chunks");
    fs::create_dir_all(out.join(".partial")).unwrap();
    assert!(!checkout_gone(&out));
    fs::remove_dir_all(&root).unwrap(); // like `git worktree remove`
    assert!(checkout_gone(&out));
}
