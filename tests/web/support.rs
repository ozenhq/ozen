//! Shared by the web tests: the built `ozen app` as a child process, raw HTTP requests, and sample folders.
use assert_cmd::Command;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, ChildStdout, Stdio};
use std::time::Duration;
use tempfile::TempDir;

/// A running `ozen app` on a temp folder. Killed when dropped.
pub struct App {
    pub child: Child,
    _stdout: BufReader<ChildStdout>,
    pub url: String,
    pub port: u16,
    pub token: String,
}

impl App {
    /// On a folder with no record mode yet, the mode is Meetings: Always would start a recording here, and a Windows
    /// runner would record. A mode the test wrote itself is kept.
    pub fn start(dir: &Path) -> App {
        if !dir.join("record-mode").exists() {
            fs::write(dir.join("record-mode"), "meetings").expect("record mode");
        }
        App::spawn(dir)
    }

    /// `ozen app` as it starts with no record mode file of its own.
    pub fn spawn(dir: &Path) -> App {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_ozen"))
            .arg("app")
            .env("OZEN_DIR", dir)
            .env("OZEN_NO_BROWSER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start ozen app");
        let mut stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut url = String::new();
        stdout.read_line(&mut url).expect("the URL line");
        let url = url.trim().to_string();
        let (port, token) = url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|r| r.split_once("/#"))
            .unwrap_or_else(|| panic!("the URL line: {url}"));
        App {
            port: port.parse().expect("a port"),
            token: token.to_string(),
            url,
            child,
            _stdout: stdout,
        }
    }

    pub fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }

    pub fn post(&self, path: &str, body: &str) -> Resp {
        let auth = self.bearer();
        send(self.port, "POST", path, &[("Authorization", &auth)], body)
    }

    pub fn state(&self) -> Value {
        let auth = self.bearer();
        let r = send(
            self.port,
            "GET",
            "/api/state",
            &[("Authorization", &auth)],
            "",
        );
        assert_eq!(r.status, 200, "{}", r.body);
        serde_json::from_str(&r.body).expect("JSON")
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Resp {
    pub status: u16,
    pub head: String,
    pub body: String,
}

/// One HTTP/1.1 request on a fresh connection. `Host` defaults to the panel's own address.
pub fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Resp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("timeout");
    // HTTP/1.0: the server then sends the body whole, not chunked (it chunks bodies over 32 KiB for 1.1)
    let mut head = format!("{method} {path} HTTP/1.0\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        head += &format!("Host: 127.0.0.1:{port}\r\n");
    }
    for (k, v) in headers {
        head += &format!("{k}: {v}\r\n");
    }
    head += &format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read");
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    Resp {
        status: head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        head: head.to_string(),
        body: body.to_string(),
    }
}

pub fn folder(files: &[(&str, String)]) -> TempDir {
    let dir = tempfile::tempdir().expect("temp folder");
    for (name, body) in files {
        fs::write(dir.path().join(name), body).expect("write fixture");
    }
    dir
}

fn line(i: usize) -> Value {
    let text = if i.is_multiple_of(5) {
        "שלום, מה שלומך היום"
    } else {
        "hello there"
    };
    json!({"id": format!("l{i:03}"), "t": 1_700_000_000.0 + i as f64 * 10.0, "spk": "a", "src": "room", "text": text})
}

/// 500 lines, every fifth one in Hebrew.
pub fn fixture() -> TempDir {
    let rows: String = (0..500).map(|i| line(i).to_string() + "\n").collect();
    folder(&[("lines.jsonl", rows)])
}

/// The model menu's chosen id, from `ozen models` on this folder.
pub fn chosen(dir: &Path) -> String {
    let out = Command::cargo_bin("ozen")
        .expect("the ozen binary")
        .env("OZEN_DIR", dir)
        .arg("models")
        .assert()
        .success();
    let menu: Value = serde_json::from_slice(&out.get_output().stdout).expect("JSON");
    menu.as_array()
        .expect("a list")
        .iter()
        .find(|m| m["on"] == true)
        .and_then(|m| m["id"].as_str())
        .expect("one model on")
        .to_string()
}
