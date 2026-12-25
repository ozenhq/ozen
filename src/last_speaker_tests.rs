use super::*;

const SAME: f32 = 0.26;

fn dana_spoke() -> LastSpeaker {
    let mut l = LastSpeaker::default();
    l.heard("mic", "Dana", 100.0, 5.0, SAME, 0.5);
    l
}

/// Who a line on `source` at `t` goes to, when Dana's similarity is `dana` and the best one `best`.
fn keeps(source: &str, t: f64, secs: f64, dana: f32, best: f32) -> Option<String> {
    dana_spoke().keeps(source, t, secs, SAME, best, |n| {
        (n == "Dana").then_some(dana)
    })
}

#[test]
fn a_short_line_near_a_tie_stays_with_the_last_speaker() {
    assert_eq!(
        keeps("mic", 110.0, 1.65, 0.21, 0.28).as_deref(),
        Some("Dana")
    );
}

#[test]
fn a_clear_match_a_long_line_or_a_stranger_wins() {
    assert_eq!(keeps("mic", 110.0, 1.65, 0.21, 0.45), None); // clearly someone else
    assert_eq!(keeps("mic", 110.0, 5.0, 0.21, 0.28), None); // long enough to trust
    assert_eq!(keeps("mic", 110.0, 1.65, 0.05, 0.10), None); // nothing like Dana
}

#[test]
fn only_recent_and_on_the_same_source() {
    assert_eq!(keeps("mic", 500.0, 1.65, 0.21, 0.28), None);
    assert_eq!(keeps("call", 110.0, 1.65, 0.21, 0.28), None);
}

#[test]
fn a_weak_short_match_does_not_change_who_spoke_last() {
    let mut l = dana_spoke();
    l.heard("mic", "Avi", 105.0, 1.5, SAME, 0.28);
    let close = |n: &str| (n == "Dana").then_some(0.21);
    assert!(l.keeps("mic", 110.0, 1.65, SAME, 0.28, close).is_some());
    l.heard("mic", "Avi", 106.0, 1.5, SAME, 0.4);
    assert!(l.keeps("mic", 110.0, 1.65, SAME, 0.28, close).is_none());
}
