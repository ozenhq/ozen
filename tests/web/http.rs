//! The panel server's HTTP checks: the token, Host and Origin, the state, and the model POST.
use crate::support::{App, chosen, fixture, folder, send};
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::Path;

#[test]
fn requests_without_or_with_a_wrong_token_get_401() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let no_token = send(app.port, "GET", "/api/state", &[], "");
    assert_eq!(no_token.status, 401);
    let wrong = send(
        app.port,
        "GET",
        "/api/state",
        &[("Authorization", "Bearer nope")],
        "",
    );
    assert_eq!(wrong.status, 401);
    for path in ["/api/start", "/api/pause", "/api/stop", "/api/mode"] {
        assert_eq!(send(app.port, "POST", path, &[], "").status, 401, "{path}");
    }
}

#[test]
fn a_foreign_origin_or_host_gets_403_even_with_the_token() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let auth = app.bearer();
    let origin = format!("http://127.0.0.1:{}", app.port);
    let own = send(
        app.port,
        "GET",
        "/api/state",
        &[("Authorization", &auth), ("Origin", &origin)],
        "",
    );
    assert_eq!(own.status, 200, "the panel's own Origin is allowed");
    let foreign_origin = send(
        app.port,
        "GET",
        "/api/state",
        &[("Authorization", &auth), ("Origin", "http://evil.example")],
        "",
    );
    assert_eq!(foreign_origin.status, 403);
    let foreign_host = send(
        app.port,
        "GET",
        "/api/state",
        &[("Authorization", &auth), ("Host", "evil.example")],
        "",
    );
    assert_eq!(foreign_host.status, 403);
    let posted = send(
        app.port,
        "POST",
        "/api/mode",
        &[("Authorization", &auth), ("Origin", "http://evil.example")],
        r#"{"mode":"meetings"}"#,
    );
    assert_eq!(posted.status, 403);
    // a name that resolves to loopback is still not the panel's address
    let alias = format!("localhost:{}", app.port);
    let rebound = send(app.port, "GET", "/", &[("Host", &alias)], "");
    assert_eq!(rebound.status, 403);
}

#[test]
fn a_good_request_gets_the_state() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let v = app.state();
    for key in ["status", "controls", "health", "lines", "models"] {
        assert!(v.get(key).is_some(), "missing {key}: {v}");
    }
}

#[test]
fn the_page_needs_no_token_and_holds_no_data() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = send(app.port, "GET", "/", &[], "");
    assert_eq!(r.status, 200);
    assert!(
        r.head
            .contains("Content-Security-Policy: default-src 'none'")
    );
    assert!(r.head.contains("Referrer-Policy: no-referrer"));
    assert!(!r.body.contains(&app.token));
}

#[test]
fn a_model_post_without_the_token_changes_nothing() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = send(app.port, "POST", "/api/model", &[], r#"{"id":"fast"}"#);
    assert_eq!(r.status, 401);
    assert_eq!(chosen(dir.path()), "whisper");
}

#[test]
fn picking_a_model_changes_the_cli_choice() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = app.post("/api/model", r#"{"id":"fast"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).expect("JSON");
    assert_eq!(v["ok"], true);
    assert_eq!(chosen(dir.path()), "fast");
}

#[test]
fn a_server_url_and_name_make_the_server_the_choice() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = app.post(
        "/api/model",
        r#"{"url":"https://speech.example.test/v1","name":"big"}"#,
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(chosen(dir.path()), "server");
}

#[test]
fn bad_model_requests_get_400_and_change_nothing() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let huge = format!(r#"{{"id":"fast","pad":"{}"}}"#, "x".repeat(5000));
    for body in [
        r#"{"id":"rm -rf"}"#,
        r#"{"url":"ftp://speech.example.test"}"#,
        r#"{}"#,
        r#"{"id":1}"#,
        r#"{"url":"https://speech.example.test","name":"two words"}"#,
        "not json",
        huge.as_str(),
    ] {
        assert_eq!(app.post("/api/model", body).status, 400, "{body}");
    }
    assert_eq!(chosen(dir.path()), "whisper");
}

#[test]
fn a_record_mode_that_is_not_always_or_meetings_gets_400() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    for body in [
        r#"{"mode":"sometimes"}"#,
        r#"{"mode":"Always"}"#,
        r#"{}"#,
        "not json",
    ] {
        assert_eq!(app.post("/api/mode", body).status, 400, "{body}");
    }
    assert_eq!(app.state()["auto"]["mode"], "meetings", "nothing changed");
}

#[test]
fn a_record_mode_is_saved_and_shown() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = app.post("/api/mode", r#"{"mode":"meetings"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).expect("JSON");
    assert_eq!(v["ok"], true);
    let saved = fs::read_to_string(dir.path().join("record-mode")).expect("the saved mode");
    assert_eq!(saved, "meetings");
    let auto = app.state()["auto"].clone();
    assert_eq!(auto["mode"], "meetings");
    assert!(auto.get("meeting").is_some());
    assert!(
        auto.get("error").is_none(),
        "errors are in health, not in auto"
    );
}

#[test]
fn an_unreadable_record_mode_file_gives_null_and_says_why() {
    let dir = folder(&[]);
    // a folder where the file should be: it exists, and it cannot be read as text
    fs::create_dir(dir.path().join("record-mode")).expect("a folder in place of the file");
    let app = App::start(dir.path());
    let state = app.state();
    assert!(state["auto"]["mode"].is_null(), "{}", state["auto"]);
    let health = state["health"].as_array().expect("health lines");
    assert!(
        health.iter().any(|l| l
            .as_str()
            .is_some_and(|s| s.starts_with("Ozen could not read the record mode file"))),
        "{health:?}"
    );
}

// Meetings records only on Windows: elsewhere the panel says so. A Windows runner does not show this.
#[test]
#[cfg(not(windows))]
fn meetings_mode_warns_that_it_only_records_on_windows() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let warning =
        "Meetings mode: recording works only on Windows, so nothing records on this platform.";
    let health = app.state()["health"].clone();
    assert!(
        health
            .as_array()
            .is_some_and(|lines| lines.iter().any(|l| l.as_str() == Some(warning))),
        "{health}"
    );
}

// Always starts a recording at launch, so these run only where that cannot record: not on a Windows runner.
#[test]
#[cfg(not(windows))]
fn the_default_record_mode_is_always() {
    let dir = folder(&[]);
    let app = App::spawn(dir.path());
    assert_eq!(app.state()["auto"]["mode"], "always");
}

#[test]
#[cfg(not(windows))]
fn always_is_saved_and_shown() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = app.post("/api/mode", r#"{"mode":"always"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let saved = fs::read_to_string(dir.path().join("record-mode")).expect("the saved mode");
    assert_eq!(saved, "always");
    assert_eq!(app.state()["auto"]["mode"], "always");
}

#[test]
fn state_answers_the_last_400_lines() {
    let dir = fixture();
    let app = App::start(dir.path());
    let v = app.state();
    let lines = v["lines"].as_array().expect("lines");
    assert_eq!(lines.len(), 400);
    assert_eq!(lines[0]["id"], "l100");
    assert_eq!(lines[399]["id"], "l499");
    assert_eq!(lines[0]["rtl"], true, "l100 is a Hebrew line");
}

#[test]
fn state_makes_no_network_call_however_many_lines() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("the port").port();
    let rows: String = (0..500)
        .map(|i| json!({"id": format!("l{i:03}"), "t": 1_700_000_000 + i * 10, "spk": "a", "src": "room", "text": "hello there"}).to_string() + "\n")
        .collect();
    // the server is the choice, saved the way `ozen model <url>` saves it
    let dir = folder(&[
        ("lines.jsonl", rows),
        (".model", "server\n".to_string()),
        (".model-server", format!("http://127.0.0.1:{port}/v1")),
    ]);
    let app = App::start(dir.path());
    let v = app.state();
    assert_eq!(v["lines"].as_array().expect("lines").len(), 400);
    match listener.accept() {
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
        Ok((_, from)) => panic!("the app connected to the speech server from {from}"),
        Err(e) => panic!("accept: {e}"),
    }
}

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
