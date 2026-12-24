//! When to end a chunk: at a pause, so a sentence reaches the transcriber right after it is said and no word is cut in
//! two. The microphone, call and computer audio always end together: the echo check compares the same moments.

const SPEECH: f32 = 0.008; // RMS; quieter sound never counts as someone talking
const PAUSE_LEVEL: f32 = 0.25; // of the chunk's loudest sound: a pause, also in a noisy room
const SHORTEST: f64 = 2.0; // seconds
const LONGEST: f64 = 15.0; // of talk without a pause, or of silence

/// How long a pause ends a chunk with `talk` seconds of speech: the longer it gets, the shorter a pause will do.
fn enough(talk: f64) -> f64 {
    match talk {
        l if l < 5.0 => 0.5,
        l if l < 9.0 => 0.3,
        _ => 0.15,
    }
}

#[derive(Default)]
struct Source {
    loudest: f32,
    last_loud: f64,
}

/// Times are seconds on any one clock.
pub struct Cuts {
    began: Option<f64>,
    spoke: Option<f64>, // when someone began to talk: silence before it doesn't make the talk any longer
    sources: [Source; 2], // microphone, call
    pub chunk: u64,     // which chunk sound belongs to now
}

impl Cuts {
    pub fn new() -> Self {
        Cuts {
            began: None,
            spoke: None,
            sources: Default::default(),
            chunk: 0,
        }
    }

    /// A buffer of the microphone or the call arrived; may start the next chunk, with this buffer in it.
    pub fn hear(&mut self, mic: bool, rms: f32, now: f64) {
        let began = *self.began.get_or_insert(now);
        let s = &mut self.sources[usize::from(!mic)];
        if rms > SPEECH.max(PAUSE_LEVEL * s.loudest) {
            s.loudest = s.loudest.max(rms);
            s.last_loud = now;
            self.spoke.get_or_insert(now);
        }
        let talk = now - self.spoke.unwrap_or(now);
        let paused = self
            .sources
            .iter()
            .all(|s| s.loudest == 0.0 || now - s.last_loud >= enough(talk));
        let ends = match self.spoke {
            Some(_) => talk >= LONGEST || now - began >= SHORTEST && paused,
            None => now - began >= LONGEST,
        };
        if ends {
            *self = Cuts {
                began: Some(now),
                spoke: None,
                sources: Default::default(),
                chunk: self.chunk + 1,
            };
        }
    }
}

/// Root mean square of 32-bit float or 16-bit samples.
pub fn level(bytes: &[u8], float: bool) -> f32 {
    let (mut sum, mut n) = (0f64, 0usize);
    let mut add = |x: f32| {
        sum += f64::from(x) * f64::from(x);
        n += 1;
    };
    if float {
        let (samples, _) = bytes.as_chunks::<4>();
        samples.iter().for_each(|s| add(f32::from_le_bytes(*s)));
    } else {
        let (samples, _) = bytes.as_chunks::<2>();
        samples
            .iter()
            .for_each(|s| add(f32::from(i16::from_le_bytes(*s)) / 32768.0));
    }
    (sum / n.max(1) as f64).sqrt() as f32
}

#[cfg(test)]
#[path = "cut_tests.rs"]
mod tests;
