//! Tagging from the panel over HTTP: the token and Origin checks on the new routes, unknown ids, names, tag, clear,
//! ignore one and ignore all, and a line's audio. Each write runs `ozen retrain` on the temp folder.
use crate::support::{App, fixture, folder, send};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// The tags of lines, as tags.json keeps them.
fn tags(dir: &Path) -> Value {
    let raw = fs::read_to_string(dir.join("tags.json")).expect("tags.json");
    serde_json::from_str(&raw).expect("JSON")
}

fn tag_of(dir: &Path, id: &str) -> String {
    tags(dir)[id]["val"].as_str().expect("a tag").to_string()
}

/// `n` lines of one run by `speaker`, ids r000...
fn speaker_rows(speaker: &str, n: usize) -> String {
    (0..n)
        .map(|i| {
            json!({"id": format!("r{i:03}"), "t": 1_700_000_000.0 + i as f64, "spk": speaker, "run": 1, "src": "room", "text": "hello"})
                .to_string()
                + "\n"
        })
        .collect()
}

#[test]
fn tag_routes_need_the_token_and_the_panel_origin() {
    let dir = fixture();
    let app = App::start(dir.path());
    let auth = app.bearer();
    let origin = "http://evil.example";
    for (method, path, body) in [
        ("GET", "/api/menu?id=l000", ""),
        ("GET", "/api/clip?id=l000", ""),
        ("POST", "/api/tag", r#"{"id":"l000","name":"Dana"}"#),
    ] {
        assert_eq!(
            send(app.port, method, path, &[], body).status,
            401,
            "{path}"
        );
        let foreign = [("Authorization", auth.as_str()), ("Origin", origin)];
        assert_eq!(
            send(app.port, method, path, &foreign, body).status,
            403,
            "{path}"
        );
        let rebound = [("Authorization", auth.as_str()), ("Host", "evil.example")];
        assert_eq!(
            send(app.port, method, path, &rebound, body).status,
            403,
            "{path}"
        );
    }
    assert!(!dir.path().join("tags.json").exists());
}

#[test]
fn unknown_lines_get_400_and_change_nothing() {
    let dir = fixture();
    let app = App::start(dir.path());
    let auth = app.bearer();
    for path in ["/api/menu?id=nope", "/api/clip?id=nope", "/api/clip"] {
        let r = send(app.port, "GET", path, &[("Authorization", &auth)], "");
        assert_eq!(r.status, 400, "{path}");
    }
    for body in [
        r#"{"id":"nope","name":"Dana"}"#,
        r#"{"ignore":"nope","all":false}"#,
        r#"{"ignore":"nope","all":true}"#,
        "not json",
    ] {
        assert_eq!(app.post("/api/tag", body).status, 400, "{body}");
    }
    assert!(!dir.path().join("tags.json").exists());
}

#[test]
fn ids_are_percent_decoded() {
    let dir = fixture();
    let app = App::start(dir.path());
    let auth = app.bearer();
    let r = send(
        app.port,
        "GET",
        "/api/menu?id=l%30%30%30",
        &[("Authorization", &auth)],
        "",
    );
    assert_eq!(r.status, 200, "{}", r.body);
    let menu: Value = serde_json::from_str(&r.body).expect("JSON");
    assert!(
        menu.as_array()
            .expect("a list")
            .iter()
            .any(|e| e["title"] == "New person…")
    );
}

#[test]
fn bad_names_get_400_and_change_nothing() {
    let dir = fixture();
    let app = App::start(dir.path());
    let long = "x".repeat(101);
    for name in [long.as_str(), "two\nlines", "bell\u{7}"] {
        let body = json!({"id": "l000", "name": name}).to_string();
        assert_eq!(app.post("/api/tag", &body).status, 400, "{name:?}");
    }
    assert!(!dir.path().join("tags.json").exists());
}

#[test]
fn tagging_writes_tags_json_and_an_empty_name_clears_it() {
    let dir = fixture();
    let app = App::start(dir.path());
    let r = app.post("/api/tag", r#"{"id":"l000","name":"  Dana Levi  "}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(tag_of(dir.path(), "l000"), "Dana Levi", "trimmed");
    let r = app.post("/api/tag", r#"{"id":"l000","name":""}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(tag_of(dir.path(), "l000"), "");
}

#[test]
fn ignore_one_line_makes_a_new_ignored_voice_each_time() {
    let dir = fixture();
    let app = App::start(dir.path());
    let r = app.post("/api/tag", r#"{"ignore":"l001","all":false}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(tag_of(dir.path(), "l001"), "Ignored");
    let r = app.post("/api/tag", r#"{"ignore":"l002","all":false}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(tag_of(dir.path(), "l002"), "Ignored 2");
}

#[test]
fn ignore_all_tags_every_line_of_an_unnamed_speaker() {
    // 500 lines by S1. The first 100 are older than the 400 the panel shows: the server still finds them.
    let dir = folder(&[("lines.jsonl", speaker_rows("S1", 500))]);
    let app = App::start(dir.path());
    let r = app.post("/api/tag", r#"{"ignore":"r000","all":true}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let all = tags(dir.path());
    assert_eq!(all.as_object().expect("a map").len(), 500);
    assert!(
        all.as_object()
            .expect("a map")
            .values()
            .all(|t| t["val"] == "Ignored")
    );
}

#[test]
fn ignore_all_is_refused_for_a_named_speaker() {
    // "a" is not an unnamed speaker (S1, S2...): the menu has no "Ignore all" entry for it
    let dir = fixture();
    let app = App::start(dir.path());
    let r = app.post("/api/tag", r#"{"ignore":"l000","all":true}"#);
    assert_eq!(r.status, 400, "{}", r.body);
    assert!(!dir.path().join("tags.json").exists());
}

#[test]
fn clip_is_404_without_audio_and_the_audio_with_a_clip_file() {
    let dir = fixture();
    let app = App::start(dir.path());
    let auth = app.bearer();
    let get = || {
        send(
            app.port,
            "GET",
            "/api/clip?id=l000",
            &[("Authorization", &auth)],
            "",
        )
    };
    let none = get();
    assert_eq!(none.status, 404);
    assert!(
        none.body.contains("no audio kept for l000"),
        "{}",
        none.body
    );
    fs::create_dir(dir.path().join("clips")).expect("clips folder");
    fs::write(dir.path().join("clips/l000.m4a"), "fake audio").expect("clip");
    let clip = get();
    assert_eq!(clip.status, 200, "{}", clip.body);
    assert!(
        clip.head.contains("Content-Type: audio/mp4"),
        "{}",
        clip.head
    );
    assert_eq!(clip.body, "fake audio");
}

#[test]
fn the_page_has_the_dialog_and_allows_only_blob_audio() {
    let dir = fixture();
    let app = App::start(dir.path());
    let r = send(app.port, "GET", "/", &[], "");
    assert!(r.head.contains("media-src blob:"), "{}", r.head);
    assert!(r.body.contains("id=\"tag\""), "the dialog is in the page");
    assert!(
        !r.body.contains("/*TAG_JS*/"),
        "the script marker is replaced"
    );
}
