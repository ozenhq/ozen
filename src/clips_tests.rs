use super::*;

#[test]
fn chunk_of_a_line_id() {
    assert_eq!(
        chunk_of("1790663679250-mic-1"),
        Some(("1790663679250-mic.wav".into(), 1790663679.25))
    );
    assert_eq!(
        chunk_of("1791137569335-call-0@0671257e"), // minted on this Mac (src/crdt.rs)
        Some(("1791137569335-call.wav".into(), 1791137569.335))
    );
    assert_eq!(chunk_of("note"), None);
}

#[test]
fn keeps_the_line_span_with_a_little_context() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("clips/1-mic-0.m4a");
    let tone: Vec<f32> = (0..SR * 5).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
    keep_at(&out, &tone, 1.0, 3.0).unwrap();
    let probe = crate::cmd("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&out)
        .output()
        .unwrap();
    let secs: f64 = String::from_utf8_lossy(&probe.stdout)
        .trim()
        .parse()
        .unwrap();
    assert!((secs - (2.0 + 2.0 * PAD)).abs() < 0.1, "{secs}s");
    assert!(!out.with_extension("part.m4a").exists());
}
