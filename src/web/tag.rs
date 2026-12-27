//! Tagging a line from the panel: the tag menu (`/api/menu`), the line's audio (`/api/clip`) and the tag itself
//! (`/api/tag`), the same as `ozen tag-menu`, `ozen play` and `ozen tag`/`ozen ignore`. Every id must be a line in
//! lines.jsonl; a request never carries a list of ids (the server finds them), so no command line gets long.
use super::{Out, Reply, log, refuse};
use crate::crdt::read_map;
use crate::{clips, error, ignore, panel, tag_menu};
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

const TAGS: &str = "tags.json";
const NAME_LIMIT: usize = 100; // characters
/// One tags.json write at a time, whichever request makes it: each write reads the whole file first.
static WRITE: Mutex<()> = Mutex::new(());

/// A missing file is empty. One that cannot be read, or a tags.json that is not a JSON object, refuses the request:
/// a write would drop what it holds.
pub(super) fn sound(path: &str, object: bool) -> bool {
    match fs::read_to_string(path) {
        Ok(text) if object => match serde_json::from_str::<serde_json::Map<String, Value>>(&text) {
            Ok(_) => true,
            Err(e) => {
                log::error(format_args!("{path}: {e}"));
                false
            }
        },
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Err(e) => {
            log::error(format_args!("{path}: {e}"));
            false
        }
    }
}

pub(super) fn known(id: &str) -> bool {
    panel::rows().iter().any(|r| panel::str_of(r, "id") == id)
}

/// The `id` of a query string, percent-decoded, when it is a line.
fn query_id(query: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == "id")
        .map(|(_, v)| v.into_owned())
        .filter(|id| known(id))
}

/// `GET /api/menu?id=`: the entries of `ozen tag-menu`.
pub fn menu(query: &str) -> Reply {
    if !sound(panel::LINES, false) {
        return refuse(500, &error::App::LinesFile);
    }
    match query_id(query) {
        Some(id) => (
            200,
            "application/json",
            tag_menu::json(&id).to_string().into_bytes(),
        ),
        None => refuse(400, &error::App::BadId),
    }
}

/// `GET /api/clip?id=`: the line's audio as audio/mp4, or the CLI's sentence when no audio is kept.
pub fn clip(query: &str) -> Reply {
    if !sound(panel::LINES, false) {
        return refuse(500, &error::App::LinesFile);
    }
    let Some(id) = query_id(query) else {
        return refuse(400, &error::App::BadId);
    };
    match clips::clip_of(&id) {
        Ok(path) => match fs::read(path) {
            Ok(bytes) => (200, "audio/mp4", bytes),
            Err(e) => clip_failed(&clips::ClipError::Read(e.to_string())),
        },
        Err(clips::ClipError::NoClip(why)) => refuse(404, &error::App::NoClip(why)),
        Err(clips::ClipError::NoLine(_)) => refuse(404, &error::App::BadId),
        Err(e) => clip_failed(&e),
    }
}

/// A clip that could not be made or read: the cause to the terminal, a fixed sentence to the page.
fn clip_failed(e: &clips::ClipError) -> Reply {
    log::error(format_args!("clip: {e}"));
    refuse(500, &error::App::ClipFailed)
}

/// `POST /api/tag` with {"id", "name"} (an empty name clears the tag) or {"ignore": id, "all": bool}.
pub fn tag(body: &[u8], run: impl Fn(&[&str]) -> io::Result<Out>) -> Reply {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return refuse(400, &error::App::BadTag);
    };
    if !sound(panel::LINES, false) {
        return refuse(500, &error::App::LinesFile);
    }
    let (ids, name) = match plan(&v) {
        Ok(plan) => plan,
        Err(why) => return refuse(400, &why),
    };
    {
        let _lock = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
        if !sound(TAGS, true) {
            return refuse(500, &error::App::TagsFile);
        }
        // an ignore is a new voice, named under the lock so two requests never pick the same name
        let name = name.unwrap_or_else(|| ignore::fresh(&read_map(TAGS)));
        if catch_unwind(AssertUnwindSafe(|| ignore::tag(&ids, &name))).is_err() {
            return refuse(500, &error::App::Save);
        }
    }
    retrain(run)
}

/// The line ids to write, and the name to write them as (None: a new ignored voice).
fn plan(v: &Value) -> Result<(Vec<String>, Option<String>), error::App> {
    if let Some(id) = v["ignore"].as_str() {
        if !known(id) {
            return Err(error::App::BadId);
        }
        if v["all"].as_bool() != Some(true) {
            return Ok((vec![id.into()], None));
        }
        return ignore_all(id).map(|ids| (ids, None));
    }
    let id = v["id"]
        .as_str()
        .filter(|id| known(id))
        .ok_or(error::App::BadId)?;
    let name = v["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| n.chars().count() <= NAME_LIMIT && !n.chars().any(char::is_control))
        .ok_or(error::App::TooLong("name", NAME_LIMIT))?;
    Ok((vec![id.into()], Some(name.into())))
}

/// The lines of the menu's "Ignore all N lines by S" entry: only an unnamed speaker has one.
fn ignore_all(id: &str) -> Result<Vec<String>, error::App> {
    tag_menu::json(id)
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| {
            e["action"] == "ignore"
                && e["title"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("Ignore all "))
        })
        .and_then(|e| e["arg"].as_array())
        .map(|ids| {
            ids.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect::<Vec<_>>()
        })
        .filter(|ids| !ids.is_empty())
        .ok_or(error::App::NoIgnoreAll)
}

/// `ozen retrain` after the tag is saved. A failure still leaves the tag saved, and the reply says so.
fn retrain(run: impl Fn(&[&str]) -> io::Result<Out>) -> Reply {
    let why = match run(&["retrain"]) {
        Ok(out) if out.ok => {
            return (
                200,
                "application/json",
                json!({"ok": true, "message": ""}).to_string().into_bytes(),
            );
        }
        Ok(out) => out.message(),
        Err(e) => e.to_string(),
    };
    log::error(format_args!("ozen retrain: {why}"));
    refuse(500, &error::App::Retrain)
}

#[cfg(test)]
#[path = "tag_tests.rs"]
mod tests;
