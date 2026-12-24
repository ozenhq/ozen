use super::*;

/// Compares with numbers exported from the Python model: `OZEN_FAST_REF`, a folder with ref.safetensors (sound,
/// mel, sub, feat, enc of one clip), and `OZEN_FAST_MINE`, the text part they came from.
#[test]
#[ignore = "needs the model files and exported numbers"]
fn matches_the_python_model() {
    let dir = std::env::var("OZEN_FAST_REF").unwrap();
    let mine = std::env::var("OZEN_FAST_MINE").ok();
    let r = candle_core::safetensors::load(format!("{dir}/ref.safetensors"), &Device::Cpu).unwrap();
    let f = Fast::load(mine.as_deref().map(Path::new)).unwrap();
    let off = |name: &str, got: &Tensor| {
        let got = got.to_device(&Device::Cpu).unwrap();
        let (got, want) = (got.to_dtype(DType::F32).unwrap(), &r[name]);
        assert_eq!(got.dims(), want.dims(), "{name}");
        let sum = |t: &Tensor| {
            let s = t.sqr().unwrap().sum_all().unwrap();
            s.to_scalar::<f32>().unwrap()
        };
        let e = (sum(&(&got - want).unwrap()) / sum(want)).sqrt();
        println!("{name}: relative error {e:.6}");
        e
    };
    let sound: Vec<f32> = r["sound"].to_vec1().unwrap();
    let (mel, heard) = f.mel.compute(&sound::level(&sound)).unwrap();
    assert!(off("mel", &mel) < 1e-4);
    let mel = mel.to_device(&f.dev).unwrap();
    assert!(off("sub", &f.encoder.shrink(&mel, &heard).unwrap().0) < 0.01);
    let x = f
        .project(&f.encoder.forward(&mel, &heard).unwrap())
        .unwrap();
    assert!(off("feat", &x) < 0.05);
    assert!(off("enc", &f.reader.forward(&x).unwrap()) < 0.05);
}

/// The same words as the Python model on every clip in `OZEN_FAST_REF`: ref.json is [{"file": "a.wav", "text": ".."}].
/// Prints the time each model takes.
#[test]
#[ignore = "needs the model files and exported texts"]
fn hears_what_the_python_model_hears() {
    let dir = std::env::var("OZEN_FAST_REF").unwrap();
    let mine = std::env::var("OZEN_FAST_MINE").ok();
    let clips: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(format!("{dir}/ref.json")).unwrap()).unwrap();
    let f = Fast::load(mine.as_deref().map(Path::new)).unwrap();
    let whisper = crate::whisper::Whisper::load().unwrap();
    let (mut same, mut seconds, mut took, mut slow) = (0, 0.0, 0.0, 0.0);
    for c in &clips {
        let path = format!("{dir}/{}", c["file"].as_str().unwrap());
        let mut wav = hound::WavReader::open(path).unwrap();
        let sound: Vec<f32> = wav
            .samples::<i16>()
            .map(|s| f32::from(s.unwrap()) / 32768.0)
            .collect();
        f.piece(&sound::level(&sound)).unwrap(); // the first run of a length compiles its kernels
        let start = std::time::Instant::now();
        let text = f.piece(&sound::level(&sound)).unwrap();
        took += start.elapsed().as_secs_f64();
        let start = std::time::Instant::now();
        whisper.decode(&sound, "", "he", None).unwrap();
        slow += start.elapsed().as_secs_f64();
        seconds += sound.len() as f64 / SR as f64;
        same += usize::from(text == c["text"]);
        if text != c["text"] {
            println!("python {}\nrust   {text}", c["text"]);
        }
    }
    println!(
        "{same} of {} the same. fast {:.0}x real time, whisper {:.1}x, fast is {:.1}x faster",
        clips.len(),
        seconds / took,
        seconds / slow,
        slow / took
    );
    assert!(
        same * 10 >= clips.len() * 9,
        "half precision may move a word or two, not more"
    );
}

#[test]
fn long_sound_is_cut_at_the_pause_and_nothing_is_lost() {
    let mut clip = vec![0.5f32; 40 * SR];
    clip[20 * SR..21 * SR].fill(0.0);
    let cut = sound::cut_at_pauses(&clip, MAX);
    assert_eq!(cut.len(), 2);
    assert!((20 * SR..21 * SR).contains(&cut[0].len()));
    assert_eq!(cut.concat(), clip);
}

#[test]
fn only_quiet_sound_is_raised() {
    let tone = |a: f32| -> Vec<f32> { (0..SR).map(|i| a * (i as f32 * 0.2).sin()).collect() };
    assert_eq!(sound::level(&tone(0.5)), tone(0.5));
    assert_eq!(sound::level(&vec![0.0; SR]), vec![0.0; SR]);
    let peak = |v: Vec<f32>| v.into_iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!((peak(sound::level(&tone(0.02))) - 0.1 * 2f32.sqrt()).abs() < 0.01);
    assert!((peak(sound::level(&tone(0.001))) - 0.01).abs() < 0.001); // 10x at most
}

#[test]
fn a_frame_looks_at_itself_and_the_eleven_before() {
    for frame in 0..30 {
        let (b, i) = (frame / 12, frame % 12);
        let seen: Vec<usize> = (0..24)
            .filter(|&j| encoder::distance_index(i, j).is_some_and(|c| c > 0))
            .filter_map(|j| encoder::context_frame(b, j, 30))
            .collect();
        assert_eq!(seen, (frame.saturating_sub(11)..=frame).collect::<Vec<_>>());
    }
}

#[test]
fn reads_the_pieces_of_a_tokenizer_file() {
    // two pieces, "ab" (with a float score and an enum type) and "\u{2581}c", then another field
    let file = [
        &b"\x0a\x0b\x0a\x02ab\x15\x00\x00\x80\x3f\x18\x01"[..],
        b"\x0a\x06\x0a\x04\xe2\x96\x81c",
        b"\x12\x01x",
    ]
    .concat();
    assert_eq!(search::pieces(&file).unwrap(), ["ab", "\u{2581}c"]);
    assert!(search::pieces(&file[..5]).is_none());
}
