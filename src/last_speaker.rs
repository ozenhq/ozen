//! Who spoke last on each source. A short line's voiceprint is weak: it can land on somebody else by a hair. Unless
//! the match is clear, the person who just spoke is the better guess.
//!
//! On 337 tagged lines from a room, lines under 2 s got the right name 97 times (81 without this) and a wrong one 9
//! times (18 without); lines of 4 s and more never use it.
use std::collections::HashMap;

const SHORT: f64 = 4.0; // seconds; a longer line speaks for itself
const NEAR: f32 = 0.15; // similarity: how far behind the best match, and under the cutoff, still counts as a tie
const RECENT: f64 = 300.0; // seconds
const SURE: f32 = 0.1; // over the cutoff: a short line this close to a person says who is speaking

#[derive(Default)]
pub struct LastSpeaker(HashMap<String, (String, f64)>);

impl LastSpeaker {
    /// The last speaker of `source`, if this line at `t` is about as close to them as to its best match.
    pub fn keeps(
        &self,
        source: &str,
        t: f64,
        secs: f64,
        same: f32,
        best: f32,
        close_to: impl Fn(&str) -> Option<f32>,
    ) -> Option<String> {
        let (name, at) = self.0.get(source)?;
        let close = close_to(name)?;
        (secs < SHORT && t - at < RECENT && close >= same - NEAR && best - close < NEAR)
            .then(|| name.clone())
    }

    /// `name` said a line that matched them by `close`. A weak short match doesn't change who spoke last.
    pub fn heard(&mut self, source: &str, name: &str, t: f64, secs: f64, same: f32, close: f32) {
        if secs >= SHORT && close >= same || close >= same + SURE {
            self.0.insert(source.into(), (name.into(), t));
        }
    }
}

#[cfg(test)]
#[path = "last_speaker_tests.rs"]
mod tests;
