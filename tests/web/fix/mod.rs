//! Fixing a line's text from the panel over HTTP: the token and Origin checks, bad requests, the files it refuses to
//! touch, saving, clearing, and a 500-line transcript. Each fix runs `ozen fix` on the temp folder.
mod dialog;

use crate::support::{App, folder, send};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// `n` lines with a voiceprint ("e"), ids l000...; every second one in Hebrew.
pub fn voiced(n: usize) -> String {
    (0..n)
        .map(|i| {
            let text = if i % 2 == 1 {
                "שלום, מה שלומך היום"
            } else {
                "hello there"
            };
            json!({"id": format!("l{i:03}"), "t": 1_700_000_000.0 + i as f64 * 10.0, "spk": "a", "src": "room", "text": text, "e": [0.1, 0.2]})
                .to_string()
                + "\n"
        })
        .collect()
}

/// The fix of a line as fixes.json keeps it: None when there is none.
fn fix_of(dir: &Path, id: &str) -> Option<String> {
    let raw = fs::read_to_string(dir.join("fixes.json")).ok()?;
    let fixes: Value = serde_json::from_str(&raw).expect("JSON");
    let v = &fixes[id];
    (v["del"] != true)
        .then(|| v["val"].as_str().map(String::from))
        .flatten()
}

#[test]
fn fix_needs_the_token_and_the_panel_origin() {
    let dir = folder(&[("lines.jsonl", voiced(1))]);
    let app = App::start(dir.path());
    let auth = app.bearer();
    let body = r#"{"id":"l000","text":"Hi"}"#;
    assert_eq!(send(app.port, "POST", "/api/fix", &[], body).status, 401);
    let foreign = [
        ("Authorization", auth.as_str()),
        ("Origin", "http://evil.example"),
    ];
    assert_eq!(
        send(app.port, "POST", "/api/fix", &foreign, body).status,
        403
    );
    let rebound = [("Authorization", auth.as_str()), ("Host", "evil.example")];
    assert_eq!(
        send(app.port, "POST", "/api/fix", &rebound, body).status,
        403
    );
    assert!(!dir.path().join("fixes.json").exists());
}

#[test]
fn bad_requests_get_400_and_save_nothing() {
    let dir = folder(&[("lines.jsonl", voiced(1))]);
    let app = App::start(dir.path());
    let long = "x".repeat(1001);
    for body in [
        r#"{"id":"nope","text":"Hi"}"#.to_string(),
        r#"{"text":"Hi"}"#.to_string(),
        r#"{"id":"l000"}"#.to_string(),
        r#"{"id":"l000","text":5}"#.to_string(),
        json!({"id": "l000", "text": long}).to_string(),
        r#"{"id":"l000","text":"bell\u0007"}"#.to_string(),
        r#"{"id":"l000","text":"two\nlines"}"#.to_string(),
        "not json".to_string(),
    ] {
        assert_eq!(app.post("/api/fix", &body).status, 400, "{body}");
    }
    assert!(!dir.path().join("fixes.json").exists());
}

#[test]
fn only_a_line_with_a_voiceprint_is_fixable() {
    let row =
        json!({"id": "n000", "t": 1_700_000_100.0, "spk": "a", "src": "room", "text": "no print"})
            .to_string();
    let dir = folder(&[("lines.jsonl", voiced(1) + &row + "\n")]);
    let app = App::start(dir.path());
    let lines = app.state()["lines"].clone();
    let fixable: Vec<_> = lines
        .as_array()
        .expect("the lines")
        .iter()
        .map(|l| (l["id"].as_str().expect("an id"), l["fixable"] == true))
        .collect();
    assert_eq!(fixable, [("l000", true), ("n000", false)]);
    let r = app.post("/api/fix", r#"{"id":"n000","text":"Hi"}"#);
    assert_eq!(r.status, 400, "{}", r.body);
    assert!(!dir.path().join("fixes.json").exists());
}

#[test]
fn corrupt_fixes_json_gets_500_and_stays_as_it_is() {
    let dir = folder(&[
        ("lines.jsonl", voiced(1)),
        ("fixes.json", "not json".to_string()),
    ]);
    let app = App::start(dir.path());
    let before = fs::read(dir.path().join("fixes.json")).expect("fixes.json");
    let r = app.post("/api/fix", r#"{"id":"l000","text":"Hi"}"#);
    assert_eq!(r.status, 500, "{}", r.body);
    assert_eq!(
        fs::read(dir.path().join("fixes.json")).expect("fixes.json"),
        before
    );
}

#[test]
fn unreadable_lines_file_gets_500() {
    let dir = folder(&[]);
    fs::create_dir(dir.path().join("lines.jsonl")).expect("a folder in place of lines.jsonl");
    let app = App::start(dir.path());
    let r = app.post("/api/fix", r#"{"id":"l000","text":"Hi"}"#);
    assert_eq!(r.status, 500, "{}", r.body);
    assert!(!dir.path().join("fixes.json").exists());
}

#[test]
fn saving_writes_fixes_json_and_the_state_shows_the_text() {
    let dir = folder(&[("lines.jsonl", voiced(3))]);
    let app = App::start(dir.path());
    let r = app.post("/api/fix", r#"{"id":"l001","text":"  Hi Dana  "}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body, "");
    assert_eq!(
        fix_of(dir.path(), "l001").as_deref(),
        Some("Hi Dana"),
        "trimmed"
    );
    let state = app.state();
    let line = state["lines"]
        .as_array()
        .expect("the lines")
        .iter()
        .find(|l| l["id"] == "l001")
        .expect("the line");
    assert_eq!(line["text"], "Hi Dana");
}

#[test]
fn a_text_that_starts_with_a_dash_is_saved_as_it_is() {
    let dir = folder(&[("lines.jsonl", voiced(1))]);
    let app = App::start(dir.path());
    let r = app.post("/api/fix", r#"{"id":"l000","text":"-5 degrees"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(fix_of(dir.path(), "l000").as_deref(), Some("-5 degrees"));
}

#[test]
fn an_empty_text_removes_the_fix() {
    let dir = folder(&[("lines.jsonl", voiced(1))]);
    let app = App::start(dir.path());
    assert_eq!(
        app.post("/api/fix", r#"{"id":"l000","text":"Hi Dana"}"#)
            .status,
        200
    );
    let r = app.post("/api/fix", r#"{"id":"l000","text":"  "}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(fix_of(dir.path(), "l000"), None);
}

#[test]
fn a_fix_in_a_500_line_transcript_saves() {
    // l000 is older than the 400 lines the page shows: the server still finds it
    let dir = folder(&[("lines.jsonl", voiced(500))]);
    let app = App::start(dir.path());
    let r = app.post("/api/fix", r#"{"id":"l000","text":"Hi Dana"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(fix_of(dir.path(), "l000").as_deref(), Some("Hi Dana"));
}

#[test]
fn the_page_has_the_fix_dialog_and_no_script_marker() {
    let dir = folder(&[("lines.jsonl", voiced(1))]);
    let app = App::start(dir.path());
    let r = send(app.port, "GET", "/", &[], "");
    assert!(
        r.body.contains("id=\"fix\""),
        "the fix dialog is in the page"
    );
    assert!(
        !r.body.contains("/*FIX_JS*/"),
        "the script marker is replaced"
    );
    assert!(
        r.body.contains("maxlength=\"1000\""),
        "the server's text limit"
    );
}
