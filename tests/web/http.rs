//! The panel server's HTTP checks: the token, Host and Origin, the state, and the model POST.
use crate::support::{App, chosen, fixture, folder, send};
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::net::TcpListener;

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
    let r = send(app.port, "POST", "/api/model", &[], r#"{"id":"whisper"}"#);
    assert_eq!(r.status, 401);
    assert_eq!(chosen(dir.path()), "fast");
}

#[test]
fn picking_a_model_changes_the_cli_choice() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let r = app.post("/api/model", r#"{"id":"whisper"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).expect("JSON");
    assert_eq!(v["ok"], true);
    assert_eq!(chosen(dir.path()), "whisper");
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
    let huge = format!(r#"{{"id":"whisper","pad":"{}"}}"#, "x".repeat(5000));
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
    assert_eq!(chosen(dir.path()), "fast");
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

#[test]
fn a_second_app_in_the_folder_is_refused_with_a_log_level() {
    let dir = folder(&[]);
    let _first = App::start(dir.path());
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ozen"))
        .arg("app")
        .env("OZEN_DIR", dir.path())
        .env("OZEN_NO_BROWSER", "1")
        .output()
        .expect("run a second ozen app");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.starts_with("ozen app: error: ozen app is already running"),
        "{err}"
    );
}
