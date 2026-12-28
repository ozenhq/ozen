//! Data files that cannot be read (issue #269): what `/api/state` says and what `ozen merge` keeps.
use crate::support::{App, folder, send};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// Line `i` of a transcript: `l<i>`, voiced when `voiced` (`ozen fix` takes only voiced lines).
fn row(i: usize, voiced: bool) -> String {
    let e = if voiced { json!([0.5]) } else { Value::Null };
    json!({"id": format!("l{i:03}"), "t": 1_700_000_000.0 + i as f64 * 10.0, "spk": "a", "src": "room", "text": "hello there", "e": e}).to_string() + "\n"
}

/// A file of `dir`, as text.
fn text(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect(name)
}

#[test]
fn a_page_load_with_no_data_files_has_no_read_errors() {
    let dir = folder(&[]);
    let v = App::start(dir.path()).state();
    assert_eq!(v["unreadable"], false);
    assert!(!v["health"].to_string().contains("could not be read"));
    assert_eq!(v["lines"].as_array().expect("lines").len(), 0);
}

#[test]
fn a_bad_tags_file_is_a_warning_and_the_lines_still_show() {
    let dir = folder(&[
        ("lines.jsonl", row(0, false) + &row(1, false)),
        ("tags.json", "{not json".to_string()),
    ]);
    let app = App::start(dir.path());
    let v = app.state();
    let health = v["health"].to_string();
    assert_eq!(v["unreadable"], false, "the transcript itself reads fine");
    assert!(health.contains("tags.json could not be read"), "{health}");
    assert!(!health.contains("line 1 column"), "raw cause: {health}");
    assert_eq!(v["lines"].as_array().expect("lines").len(), 2);
    assert_eq!(v["controls"]["start"]["enabled"], true);
    assert_eq!(text(dir.path(), "tags.json"), "{not json");
}

#[test]
fn a_fix_with_a_bad_fixes_file_writes_nothing() {
    let bad = "{not json";
    let dir = folder(&[
        ("lines.jsonl", row(0, true)),
        ("fixes.json", bad.to_string()),
    ]);
    let app = App::start(dir.path());
    let (auth, origin) = (app.bearer(), format!("http://127.0.0.1:{}", app.port));
    let body = json!({"id": "l000", "text": "fixed"}).to_string();
    let headers = [
        ("Authorization", auth.as_str()),
        ("Origin", origin.as_str()),
    ];
    let posted = send(app.port, "POST", "/api/fix", &headers, &body);
    assert_ne!(posted.status, 200, "{}", posted.body);
    assert_eq!(text(dir.path(), "fixes.json"), bad);
}

#[test]
fn a_bad_row_is_left_out_and_counted_among_150_lines() {
    let mut rows = String::new();
    for i in 0..150 {
        if i % 50 == 10 {
            rows += "not json\n";
        }
        if i % 50 == 20 {
            rows += "\n"; // blank: not a bad row
        }
        rows += &row(i, false);
    }
    rows += r#"{"id":"being-writt"#; // still being written: not counted
    let dir = folder(&[("lines.jsonl", rows)]);
    let app = App::start(dir.path());
    let v = app.state();
    let health = v["health"].to_string();
    let lines = v["lines"].as_array().expect("lines");
    assert_eq!(lines.len(), 150, "every good row shows");
    assert_eq!(lines[0]["id"], "l000");
    assert_eq!(lines[149]["id"], "l149");
    assert_eq!(v["unreadable"], true);
    assert!(health.contains("lines.jsonl: lines 11, "), "{health}");
    assert!(!health.contains("being-writt"), "{health}");
}

/// `ozen merge` of `other` into `mine`, on the built binary.
fn ozen_merge(mine: &Path, other: &Path) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_ozen"))
        .env("OZEN_DIR", mine)
        .arg("merge")
        .arg(other)
        .output()
        .expect("ozen merge runs")
}

#[test]
fn merge_stops_at_a_bad_local_file_and_writes_nothing() {
    let other = folder(&[("lines.jsonl", row(1, false))]);
    let lines = row(5, false) + "not json\n";
    let mine = folder(&[
        ("lines.jsonl", lines.clone()),
        ("tags.json", "{not json".to_string()),
        ("vocab.txt", "Dana".to_string()),
    ]);
    let out = ozen_merge(mine.path(), other.path());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("tags.json could not be read"), "{stderr}");
    assert_eq!(text(mine.path(), "lines.jsonl"), lines);
    assert_eq!(text(mine.path(), "tags.json"), "{not json");
    assert_eq!(text(mine.path(), "vocab.txt"), "Dana");
}

#[test]
fn merge_keeps_a_file_with_a_row_it_cannot_parse_and_says_so() {
    // not JSON, not UTF-8, and a corrupt last line with no newline
    for bad in [&b"not json\n"[..], b"\xff\xfe\n", b"{\"id\":\"cut"] {
        let other = folder(&[
            ("lines.jsonl", row(1, false)),
            ("tags.json", r#"{"l001":"Dana"}"#.to_string()),
        ]);
        let mine = folder(&[]);
        let lines = [row(0, false).as_bytes(), bad].concat();
        std::fs::write(mine.path().join("lines.jsonl"), &lines).expect("write");
        let out = ozen_merge(mine.path(), other.path());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{stderr}");
        assert!(stderr.contains("lines.jsonl: line 2 "), "{stderr}");
        assert_eq!(
            std::fs::read(mine.path().join("lines.jsonl")).expect("read"),
            lines
        );
        assert!(!mine.path().join("tags.json").exists(), "nothing written");
    }
}

#[test]
fn merge_stops_at_one_bad_file_of_the_other_folder() {
    let other = folder(&[
        ("lines.jsonl", row(1, false)),
        ("tags.json", r#"{"l001":"Dana"}"#.to_string()),
        ("places.json", "{not json".to_string()),
    ]);
    let mine = folder(&[]);
    let out = ozen_merge(mine.path(), other.path());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("places.json could not be read"), "{stderr}");
    assert!(!mine.path().join("lines.jsonl").exists());
    assert!(!mine.path().join("tags.json").exists());
}

#[test]
fn merge_names_the_rows_of_the_other_folder_it_cannot_read() {
    let other = folder(&[("lines.jsonl", row(1, false) + "not json\n")]);
    let mine = folder(&[]);
    let out = ozen_merge(mine.path(), other.path());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("lines.jsonl: line 2 "), "{stdout}");
    assert!(text(mine.path(), "lines.jsonl").contains("l001"));
}
