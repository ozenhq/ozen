//! Fixing a line's text from the panel (`POST /api/fix`), the same as `ozen fix ID TEXT`. Empty text removes the fix.
//! The reply is like every refusal: a status and plain text, empty on success.
use super::tag::{known, sound};
use super::{Out, Reply, log, refuse, voiced};
use crate::{error, panel};
use serde::Deserialize;
use std::io;
use std::sync::{Mutex, PoisonError};

const FIXES: &str = "fixes.json";
pub(super) const TEXT_LIMIT: usize = 1000; // characters
/// One fix at a time: the CLI reads fixes.json whole, then writes it whole.
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct Request {
    id: String,
    text: String,
}

/// `POST /api/fix` with {"id", "text"}. A bad request is refused before the CLI runs, so it cannot remove a fix.
pub fn fix(body: &[u8], run: impl Fn(&[&str]) -> io::Result<Out>) -> Reply {
    let Ok(request) = serde_json::from_slice::<Request>(body) else {
        return refuse(400, &error::App::BadFix);
    };
    if !sound(panel::LINES, false) {
        return refuse(500, &error::App::LinesFile);
    }
    let (id, text) = match plan(&request) {
        Ok(plan) => plan,
        Err(why) => return refuse(400, &why),
    };
    let _lock = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    if !sound(FIXES, true) {
        return refuse(500, &error::App::FixesFile);
    }
    match run(&["fix", id, text]) {
        Ok(out) if out.ok => (200, "text/plain; charset=utf-8", Vec::new()),
        Ok(out) => failed(id, &out.message()),
        Err(e) => failed(id, &e.to_string()),
    }
}

/// The line id and the trimmed text to write. Empty text clears the fix.
fn plan(request: &Request) -> Result<(&str, &str), error::App> {
    let id = request.id.as_str();
    if !known(id) || !voiced().contains(id) {
        return Err(error::App::BadId);
    }
    let text = request.text.trim();
    if text.chars().count() > TEXT_LIMIT || text.chars().any(char::is_control) {
        return Err(error::App::TooLong("text", TEXT_LIMIT));
    }
    Ok((id, text))
}

/// `ozen fix` failed: the cause to the terminal, a fixed sentence to the page.
fn failed(id: &str, why: &str) -> Reply {
    log::error(format_args!("ozen fix {id}: {why}"));
    refuse(500, &error::App::Fix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::fs;

    #[test]
    fn a_fix_among_500_lines_runs_ozen_fix_once() {
        let _cwd = crate::CWD.lock().unwrap_or_else(PoisonError::into_inner);
        let back = std::env::current_dir().unwrap();
        let d = tempfile::tempdir().unwrap();
        std::env::set_current_dir(d.path()).unwrap();
        let lines: String = (0..500)
            .map(|i| {
                let row =
                    json!({"id": format!("r{i:03}"), "t": i as f64, "text": "hi", "e": [0.1]});
                format!("{row}\n")
            })
            .collect();
        fs::write("lines.jsonl", lines).unwrap();
        let calls = RefCell::new(Vec::new());
        let run = |args: &[&str]| -> io::Result<Out> {
            calls.borrow_mut().push(args.join(" "));
            Ok(Out {
                ok: true,
                out: String::new(),
                err: String::new(),
            })
        };
        let (status, _, _) = fix(br#"{"id":"r000","text":"Hi"}"#, run);
        std::env::set_current_dir(back).unwrap();
        assert_eq!(status, 200);
        assert_eq!(*calls.borrow(), ["fix r000 Hi"]);
    }
}
