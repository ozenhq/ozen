//! Which speech-to-text model the transcriber uses, and switching it while it runs.
//!
//! The choice is one word in `.model` (`ozen model fast`, or Advanced settings). The transcriber reads it before
//! each chunk. Another model loads in the background while the current one keeps transcribing, and only one stays in
//! memory after that.
use crate::fast::Fast;
use crate::whisper::Whisper;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime};

const CHOICE: &str = ".model";
/// Why the chosen model isn't in use, for `ozen health`. Gone once it loads.
const PROBLEM: &str = ".model-error";
/// The fast model's text part tuned on your own voice (a file, or a link to one).
const MINE: &str = "models/fast/mine.safetensors";
const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Whisper,
    Fast,
    Mine,
}

impl Model {
    const ALL: [Model; 3] = [Model::Whisper, Model::Fast, Model::Mine];

    pub fn id(self) -> &'static str {
        match self {
            Model::Whisper => "whisper",
            Model::Fast => "fast",
            Model::Mine => "mine",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Model::Whisper => "Whisper (punctuation, slower)",
            Model::Fast => "Fast",
            Model::Mine => "My voice (fast, trained on me)",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id.trim())
    }

    /// The saved choice in `dir`. No file or an unknown word is Whisper.
    fn chosen(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(CHOICE))
            .ok()
            .and_then(|s| Self::from_id(&s))
            .unwrap_or(Model::Whisper)
    }

    fn available(self, dir: &Path) -> bool {
        self != Model::Mine || dir.join(MINE).exists()
    }
}

/// `ozen model [ID]`: save the choice, or with no ID return the current one.
pub fn choose(dir: &Path, id: Option<&str>) -> Result<Model, String> {
    let Some(id) = id else {
        return Ok(Model::chosen(dir));
    };
    let model =
        Model::from_id(id).ok_or_else(|| format!("no model {id}: choose whisper, fast or mine"))?;
    if !model.available(dir) {
        return Err(format!("put your trained file at {MINE} first"));
    }
    std::fs::write(dir.join(CHOICE), format!("{}\n", model.id())).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(dir.join(PROBLEM)); // about the choice before
    Ok(model)
}

/// JSON for the Model menu: every model with its title, whether it's chosen and whether it can be.
pub fn menu(dir: &Path) -> Value {
    let chosen = Model::chosen(dir);
    Model::ALL
        .into_iter()
        .map(|m| {
            json!({"id": m.id(), "title": m.title(), "on": m == chosen, "available": m.available(dir)})
        })
        .collect()
}

/// The line `ozen health` prints when the chosen model isn't in use.
pub fn health(dir: &Path) -> Option<String> {
    let why = std::fs::read_to_string(dir.join(PROBLEM)).ok()?;
    Some(format!("Speech model problem: {}", why.trim()))
}

enum Engine {
    Whisper(Box<Whisper>),
    Fast(Box<Fast>),
}

/// A choice, and when its file changed: retraining your voice loads the new file too.
type Wanted = (Model, Option<SystemTime>);

fn wanted() -> Wanted {
    let dir = Path::new("");
    let model = Model::chosen(dir);
    let changed = (model == Model::Mine)
        .then(|| std::fs::metadata(MINE).and_then(|m| m.modified()).ok())
        .flatten();
    (model, changed)
}

fn load(model: Model) -> Result<Engine, String> {
    let fast = |mine| Fast::load(mine).map(|f| Engine::Fast(Box::new(f)));
    match model {
        Model::Whisper => Whisper::load().map(|w| Engine::Whisper(Box::new(w))),
        Model::Fast => fast(None),
        Model::Mine => fast(Some(Path::new(MINE))),
    }
}

fn report(model: Model, e: &str) {
    println!("model {}: {e}", model.id());
    let _ = std::fs::write(PROBLEM, format!("{} did not load: {e}\n", model.title()));
}

pub struct Hearing {
    engine: Engine,
    is: Wanted,
    loading: Option<(Wanted, Receiver<Result<Engine, String>>)>,
    failed: Option<(Wanted, Instant)>,
}

impl Hearing {
    /// The chosen model, or Whisper when that one doesn't load: a transcript with it beats none.
    pub fn load() -> Result<Self, String> {
        let is = wanted();
        let (engine, is, failed) = match load(is.0) {
            Ok(e) => {
                let _ = std::fs::remove_file(PROBLEM);
                (e, is, None)
            }
            Err(e) if is.0 != Model::Whisper => {
                report(is.0, &e);
                let whisper = (Model::Whisper, None);
                (load(whisper.0)?, whisper, Some((is, Instant::now())))
            }
            Err(e) => return Err(e),
        };
        println!("speech model: {}", is.0.id());
        Ok(Hearing {
            engine,
            is,
            loading: None,
            failed,
        })
    }

    /// Follow a changed choice: start loading it, and take it over once it's ready.
    pub fn follow(&mut self) {
        let want = wanted();
        if let Some((what, ready)) = &self.loading {
            let what = *what;
            match ready.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Ok(engine)) => {
                    let _ = std::fs::remove_file(PROBLEM);
                    println!("speech model: {}", what.0.id());
                    (self.engine, self.is) = (engine, what);
                }
                Ok(Err(e)) => self.give_up(what, &e),
                Err(TryRecvError::Disconnected) => self.give_up(what, "loading it crashed"),
            }
            self.loading = None;
        }
        let too_soon = self
            .failed
            .is_some_and(|(what, at)| what == want && at.elapsed() < RETRY);
        if want == self.is || too_soon {
            return;
        }
        let (send, ready) = channel();
        std::thread::spawn(move || {
            let _ = send.send(load(want.0));
        });
        self.loading = Some((want, ready));
    }

    fn give_up(&mut self, what: Wanted, e: &str) {
        report(what.0, e);
        self.failed = Some((what, Instant::now()));
    }

    /// (text, language). `prompt` helps only Whisper.
    pub fn decode(
        &self,
        clip: &[f32],
        prompt: &str,
        lang: &str,
    ) -> candle_core::Result<(String, String)> {
        match &self.engine {
            Engine::Whisper(w) => w.decode(clip, prompt, lang, None).map(|(t, l, _)| (t, l)),
            Engine::Fast(f) => {
                let text = f.decode(clip)?;
                let lang = language(&text).unwrap_or(lang).to_string();
                Ok((text, lang))
            }
        }
    }
}

/// The language a line is mostly in: Hebrew with English terms is Hebrew.
fn language(text: &str) -> Option<&'static str> {
    let hebrew = text.chars().filter(|c| ('א'..='ת').contains(c)).count();
    let latin = text.chars().filter(char::is_ascii_alphabetic).count();
    match (hebrew, latin) {
        (0, 0) => None,
        (h, l) if h * 3 >= l => Some("he"),
        _ => Some("en"),
    }
}

#[cfg(test)]
#[path = "hearing_tests.rs"]
mod tests;
