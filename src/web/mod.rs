//! `ozen app` off macOS: a panel on 127.0.0.1 that only calls the ozen CLI. Windows adds a tray icon (tray.rs).
//! The page holds no data; every `/api` call needs the token that the URL's fragment carries.
use crate::{error, fixes, hearing, panel};
use cli::{Out, ozen_run, read};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::exit;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use tiny_http::{Header, Method, Request, Response, Server};

mod cli;
mod fix;
mod log;
mod mode;
#[cfg(any(windows, test))]
mod reach;
mod tag;
#[cfg(windows)]
mod tray;

const PAGE: &str = include_str!("page.html");
const ERRORS_JS: &str = include_str!("errors/errors.js"); // the page's error texts, put first in the script
const TAG_JS: &str = include_str!("tag.js"); // the tag dialog's script, put in the page where its marker is
const FIX_JS: &str = include_str!("fix/fix.js"); // the fix dialog's script, after the tag dialog's
const LOCK: &str = ".app.lock"; // held while `ozen app` runs: a second one in this folder is refused
const BODY_LIMIT: u64 = 4096;
const MODELS: [&str; 4] = ["whisper", "fast", "mine", "server"];
const CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; media-src blob:";

/// The bound port and this run's token. Both are checked on every request.
struct Panel {
    port: u16,
    token: String,
    auto: Mutex<mode::State>, // the record mode's watcher (mode.rs)
    wake: mpsc::Sender<()>,   // a mode change wakes the watcher
}

/// (status, Content-Type, body)
type Reply = (u16, &'static str, Vec<u8>);

fn page() -> String {
    PAGE.replace("/*ERRORS_JS*/", ERRORS_JS)
        .replace("/*NO_REASON*/", crate::error::NO_REASON)
        .replace("/*TAG_JS*/", TAG_JS)
        .replace("/*FIX_JS*/", FIX_JS)
        .replace("FIX_TEXT_LIMIT", &fix::TEXT_LIMIT.to_string())
}

/// Serves the panel until the process ends (Ctrl+C, or Quit in the tray on Windows).
pub fn run() {
    let _lock = lock();
    let server = Server::http("127.0.0.1:0")
        .unwrap_or_else(|e| stop(&error::App::Listen(io::Error::other(e))));
    let port = server.server_addr().to_ip().expect("a TCP address").port();
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS random generator");
    let token = data_encoding::HEXLOWER.encode(&bytes);
    let url = format!("http://127.0.0.1:{port}/#{token}");
    // the URL holds the token: a failure is logged without it
    let unshown = writeln!(io::stdout(), "{url}")
        .and_then(|()| io::stdout().flush())
        .err();
    #[cfg(not(windows))]
    if let Some(e) = unshown {
        stop(&error::App::AddressNotShown(e, error::Reach::Nothing)); // no address, no panel: the lock must not stay held
    }
    let (wake, woken) = mpsc::channel();
    let panel = Arc::new(Panel {
        port,
        token,
        auto: Mutex::new(mode::State::default()),
        wake,
    });
    let watcher = panel.clone();
    let watch = move || drop(thread::spawn(move || mode::watch(&watcher.auto, &woken)));
    #[cfg(not(windows))]
    watch();
    let serving = thread::spawn(move || serve(server, &panel));
    #[cfg(windows)]
    {
        let open = std::env::var_os("OZEN_NO_BROWSER")
            .is_none()
            .then_some(|| tray::open(&url));
        let end = reach::with_tray(unshown, open, watch, |s| tray::run(&url, s), log::error);
        if reach::finish(end, |why| tray::fatal(why)) {
            return; // Quit: the process ends with main
        }
    }
    serving.join().unwrap_or_else(|e| {
        let why = log::crash(&*e);
        #[cfg(windows)]
        tray::fatal(&why); // the terminal may be closed: a box shows the crash
        #[cfg(not(windows))]
        stop(&why);
    });
}

fn stop(e: &error::App) -> ! {
    // eprintln would panic on a closed stderr, and there is nowhere else to say it
    let _ = writeln!(io::stderr(), "{e}");
    exit(1)
}

/// The lock file, held for the life of the process. The OS drops it when the process ends.
fn lock() -> File {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(LOCK)
        .unwrap_or_else(|e| stop(&error::App::Lock(e)));
    match file.try_lock() {
        Ok(()) => file,
        Err(TryLockError::WouldBlock) => stop(&error::App::Running),
        Err(TryLockError::Error(e)) => stop(&error::App::Lock(e)),
    }
}

fn serve(server: Server, panel: &Arc<Panel>) {
    for req in server.incoming_requests() {
        let panel = panel.clone();
        // one thread per request: a slow command must not hold up /api/state
        thread::spawn(move || answer(req, &panel));
    }
}

fn answer(mut req: Request, panel: &Panel) {
    let (code, kind, body) = route(&mut req, panel);
    let res = Response::from_data(body)
        .with_status_code(code)
        .with_header(header("Content-Type", kind))
        .with_header(header("Content-Security-Policy", CSP))
        .with_header(header("Referrer-Policy", "no-referrer"));
    if let Err(e) = req.respond(res) {
        log::error(error::App::ReplyNotSent(code, e));
    }
}

fn route(req: &mut Request, panel: &Panel) -> Reply {
    // A page from another site, or a DNS-rebinding name, carries another Host or Origin.
    let own = format!("127.0.0.1:{}", panel.port);
    let origin = header_value(req, "Origin");
    if header_value(req, "Host").as_deref() != Some(own.as_str())
        || origin.is_some_and(|o| o != format!("http://{own}"))
    {
        return refuse(403, &error::App::Forbidden);
    }
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    if path == "/" && *req.method() == Method::Get {
        return (200, "text/html; charset=utf-8", page().into_bytes());
    }
    if !path.starts_with("/api/") {
        return refuse(404, &error::App::NotFound);
    }
    if !authorized(req, panel) {
        return refuse(401, &error::App::Unauthorized);
    }
    let method = req.method().clone();
    match (method, path) {
        (Method::Get, "/api/state") => match state(panel) {
            Ok(v) => (200, "application/json", v.to_string().into_bytes()),
            Err(e) => {
                log::error(e);
                refuse(500, &error::App::Command("status".into()))
            }
        },
        (Method::Post, "/api/start") => command(&["start"], panel),
        (Method::Post, "/api/pause") => command(&["pause"], panel),
        (Method::Post, "/api/stop") => command(&["stop"], panel),
        (Method::Post, "/api/mode") => match read_body(req) {
            Some(body) => mode::set(&body, panel),
            None => refuse(400, &error::App::BadMode),
        },
        (Method::Post, "/api/model") => model(req, panel),
        (Method::Get, "/api/menu") => tag::menu(query),
        (Method::Get, "/api/clip") => tag::clip(query),
        (Method::Post, "/api/tag") => match read_body(req) {
            Some(body) => tag::tag(&body, ozen_run),
            None => refuse(400, &error::App::BadTag),
        },
        (Method::Post, "/api/fix") => match read_body(req) {
            Some(body) => fix::fix(&body, ozen_run),
            None => refuse(400, &error::App::BadFix),
        },
        _ => refuse(404, &error::App::NotFound),
    }
}

fn refuse(code: u16, why: &error::App) -> Reply {
    (
        code,
        "text/plain; charset=utf-8",
        why.to_string().into_bytes(),
    )
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("a fixed header")
}

fn header_value(req: &Request, name: &'static str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str().to_string())
}

fn authorized(req: &Request, panel: &Panel) -> bool {
    header_value(req, "Authorization")
        .and_then(|v| v.strip_prefix("Bearer ").map(str::to_string))
        .is_some_and(|t| same(&t, &panel.token))
}

/// Compares without stopping at the first different byte.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Everything the page shows, read from the CLI and the panel's own functions (the same ones `ozen transcript` uses).
fn state(panel: &Panel) -> io::Result<Value> {
    // two processes on every poll: run them side by side
    let (status, health) = thread::scope(|s| {
        let health = s.spawn(|| read(&["health"]));
        (read(&["status"]), health.join())
    });
    let status = status?;
    // a failed health check is a warning: the buttons, Stop above all, must keep working
    let health = health
        .map_err(|_| io::Error::other("the health check panicked"))
        .and_then(|h| h)
        .unwrap_or_else(|e| {
            log::warn(e);
            error::App::Command("health".into()).to_string()
        });
    let mut health: Vec<String> = health
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(String::from)
        .collect();
    health.extend(mode::health(panel));
    let (shown, review) = lines();
    Ok(json!({
        "status": status,
        "controls": panel::controls_json(&status, false),
        "health": health,
        "lines": shown,
        "review": review,
        "models": hearing::menu(Path::new("")),
        "auto": mode::status(panel),
    }))
}

/// The ids of the lines `ozen fix` takes: those with a voiceprint. The page offers them and `/api/fix` accepts them.
fn voiced() -> HashSet<String> {
    fixes::lines()
        .iter()
        .map(|r| panel::str_of(r, "id").to_string())
        .collect()
}

/// The transcript's lines, each with `fixable`, and the ids Review asks about now (most uncertain first): the
/// unsure lines whose `until` is not past yet. Both come from one `transcript_json` call.
fn lines() -> (Value, Vec<String>) {
    let mut t = panel::transcript_json("");
    let mut lines = t["lines"].take();
    let voiced = voiced();
    for line in lines.as_array_mut().into_iter().flatten() {
        line["fixable"] = json!(line["id"].as_str().is_some_and(|id| voiced.contains(id)));
    }
    let now = chrono::Utc::now().timestamp() as f64;
    let review = t["review"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|u| u["until"].as_f64().is_some_and(|until| until >= now))
        .filter_map(|u| u["id"].as_str().map(String::from))
        .collect();
    (lines, review)
}

/// Runs a command for the panel: {"ok", "message"}. A failure is printed here in full; the page gets the CLI's
/// own message, or a plain one when it crashed. A success of start, pause or stop clears the record mode's kept error.
fn command(args: &[&str], panel: &Panel) -> Reply {
    let failed = || error::App::Command(args[0].to_string()).to_string();
    let (ok, message) = match ozen_run(args) {
        Ok(out) => {
            if !out.ok {
                log::error(format_args!("ozen {}: {}", args[0], out.message()));
            }
            match (out.ok, out.reason()) {
                (true, _) => (true, out.message()),
                (false, Some(reason)) => (false, reason),
                (false, None) => (false, failed()),
            }
        }
        Err(e) => {
            log::error(format_args!("ozen {}: {e}", args[0]));
            (false, failed())
        }
    };
    if ok && clears_kept_error(args) {
        mode::clear_error(&panel.auto);
    }
    (
        200,
        "application/json",
        json!({"ok": ok, "message": message})
            .to_string()
            .into_bytes(),
    )
}

/// Only a recording command says whether the kept automatic error still applies. `model` does not.
fn clears_kept_error(args: &[&str]) -> bool {
    matches!(args.first(), Some(&("start" | "pause" | "stop")))
}

/// The request body, or None when it is over BODY_LIMIT or cannot be read.
fn read_body(req: &mut Request) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = req.as_reader().take(BODY_LIMIT + 1).read_to_end(&mut bytes);
    if let Err(e) = &read {
        log::error(format_args!("request body: {e}"));
    }
    (read.is_ok() && bytes.len() as u64 <= BODY_LIMIT).then_some(bytes)
}

/// `POST /api/model` with {"id": ...} or {"url": ..., "name": ...}. Anything else is refused before the CLI runs.
fn model(req: &mut Request, panel: &Panel) -> Reply {
    let Some(body) = read_body(req) else {
        return refuse(400, &error::App::BadModel);
    };
    match model_args(&body) {
        Ok(args) => command(&args.iter().map(String::as_str).collect::<Vec<_>>(), panel),
        Err(why) => refuse(400, &why),
    }
}

fn model_args(body: &[u8]) -> Result<Vec<String>, error::App> {
    let v: Value = serde_json::from_slice(body).map_err(|_| error::App::BadModel)?;
    if let Some(id) = v["id"].as_str() {
        return MODELS
            .contains(&id)
            .then(|| vec!["model".to_string(), id.to_string()])
            .ok_or(error::App::BadModel);
    }
    let url = v["url"]
        .as_str()
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .ok_or(error::App::BadModel)?;
    let mut args = vec!["model".to_string(), url.to_string()];
    if let Some(name) = v["name"].as_str().filter(|n| !n.is_empty()) {
        if name.contains(char::is_whitespace) {
            return Err(error::App::ModelName);
        }
        args.push(name.to_string());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_compares_whole_strings() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "ab"));
    }

    #[test]
    fn only_start_pause_and_stop_clear_the_kept_error() {
        for verb in ["start", "pause", "stop"] {
            assert!(clears_kept_error(&[verb]), "{verb}");
        }
        assert!(!clears_kept_error(&["model", "fast"]));
        assert!(!clears_kept_error(&["model", "https://h/v1"]));
        assert!(!clears_kept_error(&[]));
    }

    #[test]
    fn model_args_take_only_known_ids_and_http_urls() {
        assert_eq!(model_args(br#"{"id":"fast"}"#).unwrap(), ["model", "fast"]);
        assert!(model_args(br#"{"id":"rm -rf"}"#).is_err());
        assert!(model_args(br#"{"url":"https://h/v1","name":"two words"}"#).is_err());
        assert!(model_args(br#"{"url":"ftp://x"}"#).is_err());
        assert_eq!(
            model_args(br#"{"url":"https://h/v1","name":""}"#).unwrap(),
            ["model", "https://h/v1"]
        );
        assert_eq!(
            model_args(br#"{"url":"https://h/v1","name":"big"}"#).unwrap(),
            ["model", "https://h/v1", "big"]
        );
    }
}
