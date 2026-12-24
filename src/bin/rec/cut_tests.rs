use super::*;

/// Feeds 20 ms buffers: (seconds, microphone level, call level) one after another. The seconds where chunks ended.
fn ends(parts: &[(f64, f32, f32)]) -> Vec<f64> {
    let (mut cuts, mut t, mut out) = (Cuts::new(), 0.0, vec![]);
    for &(secs, mic, call) in parts {
        for _ in 0..(secs * 50.0).round() as usize {
            for (is_mic, level) in [(true, mic), (false, call)] {
                let before = cuts.chunk;
                cuts.hear(is_mic, level, t);
                if cuts.chunk != before {
                    out.push((t * 10.0).round() / 10.0);
                }
            }
            t += 0.02;
        }
    }
    out
}

#[test]
fn a_sentence_ends_its_chunk_half_a_second_later() {
    assert_eq!(ends(&[(3.0, 0.03, 0.0), (2.0, 0.001, 0.0)]), [3.5]);
}

#[test]
fn a_short_word_waits_for_more() {
    assert_eq!(ends(&[(0.5, 0.03, 0.0), (1.0, 0.001, 0.0)]), [0.0; 0]);
    assert_eq!(ends(&[(0.5, 0.03, 0.0), (3.0, 0.001, 0.0)]), [2.0]);
}

#[test]
fn a_breath_inside_a_sentence_does_not_cut_it() {
    let talk = [(2.5, 0.03, 0.0), (0.3, 0.001, 0.0), (1.0, 0.03, 0.0)];
    assert_eq!(ends(&talk), [0.0; 0]);
}

#[test]
fn long_speech_ends_at_a_smaller_pause() {
    assert_eq!(ends(&[(10.0, 0.03, 0.0), (0.3, 0.001, 0.0)]), [10.1]);
}

#[test]
fn talk_or_silence_without_a_pause_ends_at_fifteen_seconds() {
    assert_eq!(ends(&[(31.0, 0.03, 0.0)]), [15.0, 30.1]);
    assert_eq!(ends(&[(31.0, 0.001, 0.0)]), [15.0, 30.0]);
}

#[test]
fn nobody_is_cut_while_the_other_side_talks() {
    let call = [(3.0, 0.03, 0.03), (3.0, 0.001, 0.03), (1.0, 0.001, 0.0)];
    assert_eq!(ends(&call), [6.3]);
}

#[test]
fn a_noisy_room_still_has_pauses() {
    assert_eq!(ends(&[(3.0, 0.08, 0.0), (1.0, 0.012, 0.0)]), [3.5]);
}

#[test]
fn level_of_both_sample_kinds() {
    let floats: Vec<u8> = [0.5f32, -0.5]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let ints: Vec<u8> = [16384i16, -16384]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    assert_eq!((level(&floats, true), level(&ints, false)), (0.5, 0.5));
    assert_eq!(level(&[], true), 0.0);
}

#[test]
fn silence_before_a_sentence_does_not_make_it_long() {
    // a breath of 0.3 s, 10 s into the chunk but 1 s into the sentence
    let said = [
        (10.0, 0.001, 0.0),
        (1.0, 0.03, 0.0),
        (0.3, 0.001, 0.0),
        (1.5, 0.03, 0.0),
        (1.0, 0.001, 0.0),
    ];
    assert_eq!(ends(&said), [13.3]);
}

#[test]
fn a_sentence_that_starts_late_is_not_cut_at_fifteen_seconds() {
    assert_eq!(
        ends(&[(14.0, 0.001, 0.0), (4.0, 0.03, 0.0), (1.0, 0.001, 0.0)]),
        [18.5]
    );
}
