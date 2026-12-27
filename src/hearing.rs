//! Which speech-to-text model the transcriber uses, and switching it while it runs.
//!
//! The choice is one word in `.model` (`ozen model fast`, or Advanced settings). The transcriber reads it before
//! each chunk. Another model loads in the background while the current one keeps transcribing, and only one stays in
//! memory after that. `server` is a speech-to-text server the user set (`ozen model <url> [name]`, line in `.model-server`).
use crate::fast::Fast;
use crate::server::{self, Server};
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
/// The saved server, `<url> [name]`. Kept when you switch to another model.
const SERVER: &str = ".model-server";
const RETRY: Duration = Duration::from_secs(60);
/// Wait between tries at a server that refused a clip. Same pause as a full disk in transcribe.rs.
const SERVER_PAUSE: Duration = Duration::from_secs(10);
/// The model until you choose one. Only the macOS build uses the GPU; on a CPU, Whisper is far slower than live speech.
const DEFAULT: Model = if cfg!(target_os = "macos") {
    Model::Whisper
} else {
    Model::Fast
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model {
    Whisper,
    Fast,
    Mine,
    Server,
}

impl Model {
    const ALL: [Model; 4] = [Model::Whisper, Model::Fast, Model::Mine, Model::Server];

    pub fn id(self) -> &'static str {
        match self {
            Model::Whisper => "whisper",
            Model::Fast => "fast",
            Model::Mine => "mine",
            Model::Server => "server",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Model::Whisper => "Whisper (punctuation, slower)",
            Model::Fast => "Fast",
            Model::Mine => "My voice (fast, trained on me)",
            Model::Server => "Speech server",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id.trim())
    }

    /// The saved choice in `dir`. No file or an unknown word is [`DEFAULT`].
    fn chosen(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(CHOICE))
            .ok()
            .and_then(|s| Self::from_id(&s))
            .unwrap_or(DEFAULT)
    }

    fn available(self, dir: &Path) -> bool {
        match self {
            Model::Mine => dir.join(MINE).exists(),
            Model::Server => Server::from_line(&saved(dir)).is_ok(),
            _ => true,
        }
    }

    /// The menu lists a server only once one is saved.
    fn listed(self, dir: &Path) -> bool {
        self != Model::Server || self.available(dir)
    }
}

/// The saved server line in `dir`, trimmed; empty when none is saved.
fn saved(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(SERVER))
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `ozen model [ID [NAME]]`: save the choice, or with no ID return the current one. ID is a model id, `server`
/// (the saved server), or an `http://` or `https://` URL to save as the server, with an optional model NAME.
pub fn choose(dir: &Path, id: Option<&str>, name: Option<&str>) -> Result<Model, String> {
    let Some(id) = id else {
        return Ok(Model::chosen(dir));
    };
    let model = if id.starts_with("http://") || id.starts_with("https://") {
        let server = Server::new(id, name)?;
        if let Some(why) = server.refusal(crate::server::key().as_deref()) {
            return Err(why.into());
        }
        if let Some(warning) = server.warning() {
            eprintln!("{warning}");
        }
        let line = server.line();
        std::fs::write(dir.join(SERVER), format!("{line}\n")).map_err(|e| e.to_string())?;
        Model::Server
    } else if name.is_some() {
        return Err(crate::error::BadServer::NameWithoutUrl.into());
    } else {
        Model::from_id(id).ok_or_else(|| {
            format!(
                "no model {}: choose whisper, fast, mine, server or a server URL",
                crate::error::redact(id)
            )
        })?
    };
    if !model.available(dir) {
        return Err(match model {
            Model::Server => crate::error::BadServer::NoneSaved.to_string(),
            _ => format!("put your trained file at {MINE} first"),
        });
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
        .filter(|m| m.listed(dir))
        .map(|m| {
            let title = match m {
                Model::Server => format!("{}: {}", m.title(), saved(dir)),
                _ => m.title().to_string(),
            };
            json!({"id": m.id(), "title": title, "on": m == chosen, "available": m.available(dir)})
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
    Server(Server),
}

/// A choice, and what it depends on: when My voice's file changed (retraining loads the new file too), and the saved
/// line for the server (a new URL or name loads too).
type Wanted = (Model, Option<SystemTime>, String);

fn wanted() -> Wanted {
    let dir = Path::new("");
    let model = Model::chosen(dir);
    let changed = (model == Model::Mine)
        .then(|| std::fs::metadata(MINE).and_then(|m| m.modified()).ok())
        .flatten();
    let line = if model == Model::Server {
        saved(dir)
    } else {
        String::new()
    };
    (model, changed, line)
}

fn load(what: &Wanted) -> Result<Engine, String> {
    let fast = |mine| Fast::load(mine).map(|f| Engine::Fast(Box::new(f)));
    match what.0 {
        Model::Whisper => Whisper::load().map(|w| Engine::Whisper(Box::new(w))),
        Model::Fast => fast(None),
        Model::Mine => fast(Some(Path::new(MINE))),
        Model::Server => Ok(Engine::Server(Server::from_line(&what.2)?)),
    }
}

/// A loaded server is no fix for the problem: only a clip it transcribes is. Other models clear it when they load.
fn clear_problem(model: Model) {
    if model != Model::Server {
        let _ = std::fs::remove_file(PROBLEM);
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
        let (engine, is, failed) = match load(&is) {
            Ok(e) => {
                clear_problem(is.0);
                (e, is, None)
            }
            Err(e) if is.0 != Model::Whisper => {
                report(is.0, &e);
                let whisper: Wanted = (Model::Whisper, None, String::new());
                (load(&whisper)?, whisper, Some((is, Instant::now())))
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
            let what = what.clone();
            match ready.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Ok(engine)) => {
                    clear_problem(what.0);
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
            .as_ref()
            .is_some_and(|(what, at)| *what == want && at.elapsed() < RETRY);
        if want == self.is || too_soon {
            return;
        }
        let (send, ready) = channel();
        let asked = want.clone();
        std::thread::spawn(move || {
            let _ = send.send(load(&asked));
        });
        self.loading = Some((want, ready));
    }

    fn give_up(&mut self, what: Wanted, e: &str) {
        report(what.0, e);
        self.failed = Some((what, Instant::now()));
    }

    /// (text, language). `prompt` helps only Whisper. A server that refuses or doesn't answer keeps the clip: this
    /// waits, says so for `ozen health`, and tries again with whatever model is chosen then. Nothing else is replayed.
    pub fn decode(
        &mut self,
        clip: &[f32],
        prompt: &str,
        lang: &str,
    ) -> Result<(String, String), String> {
        let mut said = false;
        loop {
            match self.decode_once(clip, prompt, lang) {
                Ok(heard) => {
                    if matches!(self.engine, Engine::Server(_)) {
                        let _ = std::fs::remove_file(PROBLEM);
                    }
                    return Ok(heard);
                }
                Err(server::Error::Skip(e)) => return Err(e),
                Err(server::Error::Retry(why)) => {
                    if !said {
                        println!("speech server: {why}; keeping the chunks and trying again");
                        said = true;
                    }
                    let line = format!(
                        "the speech server did not take the clip ({why}); chunks are kept and retried"
                    );
                    let _ = std::fs::write(PROBLEM, format!("{line}\n"));
                    std::thread::sleep(SERVER_PAUSE);
                    self.follow();
                }
            }
        }
    }

    fn decode_once(
        &self,
        clip: &[f32],
        prompt: &str,
        lang: &str,
    ) -> Result<(String, String), server::Error> {
        let skip = |e: candle_core::Error| server::Error::Skip(e.to_string());
        match &self.engine {
            Engine::Whisper(w) => w
                .decode(clip, prompt, lang, None)
                .map(|(t, l, _)| (t, l))
                .map_err(skip),
            Engine::Fast(f) => f.decode(clip).map(|t| with_language(t, lang)).map_err(skip),
            Engine::Server(s) => s
                .transcribe(clip, server::key().as_deref())
                .map(|t| with_language(t, lang)),
        }
    }
}

/// The text with its language: the one it is mostly written in, else the one asked for.
fn with_language(text: String, lang: &str) -> (String, String) {
    let lang = language(&text).unwrap_or(lang).to_string();
    (text, lang)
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
