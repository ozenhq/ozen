use super::load_audio;
use crate::chunks::Recorder;
use crate::cut::Cuts;
use std::sync::{Arc, Mutex};

#[test]
fn a_recorder_chunk_loads_as_16khz_speech() {
    let dir = std::env::temp_dir().join(format!("ozen-chunk-load-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".partial")).unwrap();
    let rec = Recorder::new(&dir, &Arc::new(Mutex::new(Cuts::new())));
    // one second of 48 kHz float32 mono, the format both recorders write
    let bytes: Vec<u8> = [0.25f32; 48000]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    rec.write("call", &[&bytes], 48000, 1, true, 32);
    rec.finish_all();
    let chunk = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "wav"))
        .unwrap();
    let samples = load_audio(&chunk).unwrap();
    assert_eq!(samples.len(), 16000);
    std::fs::remove_dir_all(&dir).unwrap();
}
