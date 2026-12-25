//! The panel's menu for tagging a line (`ozen tag-menu`): hearing it first, people, a new person, ignoring the
//! voice, and clearing the tag. The menu bar app draws it (src/bin/bar/tag_menu.rs).
use crate::crdt::read_map;
use crate::fixes::read;
use crate::ignore::is_ignored;
use crate::panel::{rows, str_of};
use crate::voices::{anon, speaker};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;

type Row = Map<String, Value>;

const TAGS: &str = "tags.json";
const LABELS: &str = "labels.json";
const REGISTRY: &str = "voices/voices";
const SAME_HOUR: f64 = 3600.0; // older lines carry no run: an S-label's lines within an hour are one voice

fn item(title: &str, action: &str, arg: Value) -> Value {
    json!({"title": title, "action": action, "arg": arg})
}

/// The menu for tagging line `id`: hearing it first when its audio is `playable`, people you can pick, a new person,
/// ignoring the voice (as a new ignored voice or one already ignored), every line of this run's unnamed speaker at
/// once, and clearing the tag.
/// Actions: "play" (arg: line id), "tag" (arg: name), "new", "ignore" (arg: line ids), "separator".
pub(crate) fn tag_menu(
    id: &str,
    rows: &[Row],
    tags: &Row,
    labels: &Row,
    registry: &[String],
    playable: bool,
) -> Vec<Value> {
    let tagged = tags.values().filter_map(Value::as_str);
    let people: BTreeSet<&str> = registry
        .iter()
        .map(String::as_str)
        .chain(tagged.clone())
        .filter(|n| !n.is_empty() && !is_ignored(n))
        .collect();
    let mut menu: Vec<Value> = vec![];
    if playable {
        let d = rows
            .iter()
            .find(|r| str_of(r, "id") == id)
            .and_then(|r| r.get("d")?.as_f64());
        let title = match d {
            Some(d) => format!("▶ Play ({}s)", d.round().max(1.0)),
            None => "▶ Play".into(),
        };
        menu.push(item(&title, "play", json!(id)));
        menu.push(item("", "separator", Value::Null));
    }
    let named = menu.len();
    menu.extend(people.iter().map(|n| item(n, "tag", json!(n))));
    if menu.len() > named {
        menu.push(item("", "separator", Value::Null));
    }
    menu.push(item("New person…", "new", Value::Null));
    menu.push(item("Ignore this voice", "ignore", json!([id])));
    let ignored: BTreeSet<&str> = tagged.filter(|n| is_ignored(n)).collect();
    for n in ignored {
        menu.push(item(&format!("Same voice as {n}"), "tag", json!(n)));
    }
    // Only session labels: a named person (you) is never one click from being ignored.
    if let Some(line) = rows.iter().find(|r| str_of(r, "id") == id)
        && let spk = speaker(line, tags, labels)
        && anon(spk)
    {
        let run = line.get("run").and_then(Value::as_i64);
        let t = line.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        // S1, S2... restart with the transcriber, so only that run's lines are the same voice.
        let same: Vec<&str> = rows
            .iter()
            .filter(|r| speaker(r, tags, labels) == spk)
            .filter(|r| match run {
                Some(_) => r.get("run").and_then(Value::as_i64) == run,
                None => (r.get("t").and_then(Value::as_f64).unwrap_or(0.0) - t).abs() < SAME_HOUR,
            })
            .map(|r| str_of(r, "id"))
            .collect();
        let s = if same.len() == 1 { "" } else { "s" };
        menu.push(item(
            &format!("Ignore all {} line{s} by {spk}", same.len()),
            "ignore",
            json!(same),
        ));
    }
    menu.push(item("", "separator", Value::Null));
    menu.push(item("Clear tag", "tag", json!("")));
    menu
}

fn registry() -> Vec<String> {
    fs::read_dir(REGISTRY)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            read(f.path().to_str()?)
                .get("name")?
                .as_str()
                .map(String::from)
        })
        .collect()
}

pub fn json(id: &str) -> Value {
    json!(tag_menu(
        id,
        &rows(),
        &read_map(TAGS),
        &read(LABELS),
        &registry(),
        crate::clips::playable(id),
    ))
}

#[cfg(test)]
#[path = "tag_menu_tests.rs"]
mod tests;
