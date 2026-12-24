use super::*;

#[test]
fn percentile_interpolates_like_numpy() {
    let v = [4.0, 1.0, 3.0, 2.0];
    assert_eq!(percentile(&v, 10.0), 1.3); // np.percentile([4,1,3,2], 10)
    assert_eq!(percentile(&v, 95.0), 3.85);
    assert_eq!(percentile(&[5.0], 50.0), 5.0);
}

#[test]
fn utterances_split_on_pauses_over_room_noise() {
    // overlap.py's self-check, with a tone for the voice: steady noise at SPEECH_RMS is no speech; a voice
    // 6 dB over it is, and a 0.5s pause splits it
    let mut seed = 1u64;
    let mut noise = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as f32 / (1u64 << 31) as f32 - 0.5) * 2.0 * SPEECH_RMS * 3f32.sqrt()
    };
    let room: Vec<f32> = (0..15 * SR).map(|_| noise()).collect();
    let floor = percentile(&frame_rms(&room), 10.0);
    assert!(
        utterances(&room, floor, 0.3).is_empty(),
        "room noise passed as speech"
    );
    let mut talk = room.clone();
    let tone = |i: usize| (i as f32 * 0.1).sin() * 4.0 * SPEECH_RMS;
    for (i, v) in talk.iter_mut().enumerate() {
        if (3 * SR..5 * SR).contains(&i) || (5 * SR + SR / 2..7 * SR).contains(&i) {
            *v += tone(i);
        }
    }
    let got = utterances(&talk, floor, 0.3);
    assert_eq!(
        got.len(),
        2,
        "{:?}",
        got.iter().map(|g| g.0).collect::<Vec<_>>()
    );
    assert!((got[0].0 - 2.91).abs() < 0.02 && (got[1].0 - 5.41).abs() < 0.02);
}

#[test]
fn unleak_silences_the_quieter_track() {
    let a = vec![1.0f32; FRAME * 2];
    let mut b = vec![0.05f32; FRAME * 2]; // under LEAK x the other track: leak
    b[FRAME..].fill(1.0);
    let out = unleak(&[a, b]);
    assert!(out[0].iter().all(|v| *v == 1.0));
    assert!(out[1][..FRAME].iter().all(|v| *v == 0.0) && out[1][FRAME..].iter().all(|v| *v == 1.0));
}

/// 16 kHz tone: (seconds, RMS) one after another.
fn tone(parts: &[(f64, f32)]) -> Vec<f32> {
    let mut out = vec![];
    for &(secs, level) in parts {
        let n = (secs * SR as f64) as usize;
        out.extend((0..n).map(|i| level * std::f32::consts::SQRT_2 * (i as f32 * 0.7).sin()));
    }
    out
}

/// The utterances of `parts`, as (start, end) in tenths of a second.
fn heard(parts: &[(f64, f32)], floor: f32) -> Vec<(i32, i32)> {
    let audio = tone(parts);
    let tenths = |s: f64| (s * 10.0).round() as i32;
    utterances(&audio, floor, 0.3)
        .iter()
        .map(|(t, c)| (tenths(*t), tenths(t + c.len() as f64 / SR as f64)))
        .collect()
}

#[test]
fn a_sentence_keeps_its_quiet_start_and_end() {
    let said = [
        (1.0, 0.0005),
        (0.5, 0.007),
        (1.0, 0.03),
        (0.5, 0.007),
        (1.0, 0.0005),
    ];
    assert_eq!(heard(&said, 0.0005), [(9, 31)]);
}

#[test]
fn quiet_sound_alone_is_still_no_speech() {
    assert_eq!(
        heard(&[(1.0, 0.0005), (1.0, 0.007), (1.0, 0.0005)], 0.0005),
        []
    );
}

#[test]
fn a_noisy_room_does_not_stretch_a_sentence() {
    let said = [(1.0, 0.006), (1.0, 0.05), (1.0, 0.006)];
    assert_eq!(heard(&said, 0.006), [(9, 21)]);
}

#[test]
fn a_pause_still_splits_two_turns() {
    let said = [(1.0, 0.03), (0.3, 0.007), (0.6, 0.0005), (1.0, 0.03)];
    assert_eq!(heard(&said, 0.0005), [(0, 14), (18, 29)]);
}
