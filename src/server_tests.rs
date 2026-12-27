use super::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// One request as sent: headers, then the body its Content-Length names.
fn read_request(s: &mut TcpStream) -> Vec<u8> {
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = s.read(&mut chunk).unwrap();
        assert!(n > 0, "client closed before the request ended");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = find(&buf, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_lowercase();
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map_or(0, |v| v.trim().parse().unwrap());
            if buf.len() >= end + 4 + len {
                return buf;
            }
        }
    }
}

/// A local stub: answers each connection with the next `(status, body)`, and returns what it read.
fn stub(answers: &[(u16, &str)]) -> (String, std::thread::JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let answers: Vec<(u16, String)> = answers.iter().map(|(c, b)| (*c, b.to_string())).collect();
    let handle = std::thread::spawn(move || {
        let mut seen = vec![];
        for (code, body) in answers {
            let (mut s, _) = listener.accept().unwrap();
            seen.push(read_request(&mut s));
            let head = format!(
                "HTTP/1.1 {code} Stub\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(body.as_bytes()).unwrap();
        }
        seen
    });
    (url, handle)
}

fn clip() -> Vec<f32> {
    vec![0.0; 1600]
}

#[test]
fn sends_a_16k_mono_wav_to_the_endpoint() {
    let (url, seen) = stub(&[(200, r#"{"text":" hello there "}"#)]);
    let s = Server::new(&url, Some("large-v3")).unwrap();
    assert_eq!(s.transcribe(&clip(), None), Ok("hello there".into()));
    let req = &seen.join().unwrap()[0];
    assert!(req.starts_with(b"POST /v1/audio/transcriptions HTTP/1.1"));
    assert!(find(req, b"name=\"file\"; filename=\"clip.wav\"").is_some());
    assert!(
        find(req, b"\r\n\r\nlarge-v3\r\n").is_some(),
        "model name part"
    );
    let wav = find(req, b"RIFF").expect("WAV body");
    let fmt = find(&req[wav..], b"fmt ").unwrap() + wav + 8;
    assert_eq!(u16::from_le_bytes([req[fmt + 2], req[fmt + 3]]), 1, "mono");
    assert_eq!(
        u32::from_le_bytes(req[fmt + 4..fmt + 8].try_into().unwrap()),
        16000
    );
}

#[test]
fn no_model_name_means_no_model_part() {
    let (url, seen) = stub(&[(200, r#"{"text":"hi"}"#)]);
    let s = Server::new(&url, None).unwrap();
    assert_eq!(s.transcribe(&clip(), None), Ok("hi".into()));
    assert!(find(&seen.join().unwrap()[0], b"name=\"model\"").is_none());
}

#[test]
fn the_key_is_a_bearer_header_and_nothing_else() {
    let (url, seen) = stub(&[(200, r#"{"text":"hi"}"#)]);
    let s = Server::new(&url, None).unwrap();
    assert!(s.transcribe(&clip(), Some("sk-test")).is_ok());
    let req = &seen.join().unwrap()[0];
    let head_end = find(req, b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&req[..head_end]).to_lowercase(); // header names come lowercase
    assert!(head.contains("authorization: bearer sk-test"), "{head}");
    assert!(
        find(&req[head_end..], b"sk-test").is_none(),
        "the key stays out of the body"
    );
}

#[test]
fn the_key_does_not_go_to_a_remote_plain_http_server() {
    // example.com is never contacted: the check happens before any connection.
    let s = Server::new("http://example.com/v1", None).unwrap();
    assert!(matches!(
        s.transcribe(&clip(), Some("sk-test")),
        Err(Error::Retry(_))
    ));
}

#[test]
fn only_https_and_loopback_may_get_the_key() {
    let key_ok = |u: &str| Server::new(u, None).unwrap().private();
    assert!(key_ok("https://stt.example.com/v1"));
    assert!(key_ok("http://127.0.0.1:8080/v1"));
    assert!(key_ok("http://localhost:8080/v1"));
    assert!(key_ok("http://[::1]:8080/v1"));
    assert!(!key_ok("http://192.168.1.5:8080/v1"));
    assert!(!key_ok("http://stt.example.com/v1"));
}

#[test]
fn a_remote_plain_http_server_is_refused_with_a_key_and_warned_without() {
    let remote = Server::new("http://stt.example.com/v1", None).unwrap();
    assert!(remote.refusal(Some("sk-test")).is_some());
    assert!(remote.refusal(None).is_none());
    assert!(remote.warning().is_some());
    let local = Server::new("http://127.0.0.1:8080/v1", None).unwrap();
    assert!(local.refusal(Some("sk-test")).is_none() && local.warning().is_none());
}

#[test]
fn every_error_status_keeps_the_clip() {
    let codes = [400, 401, 403, 404, 413, 415, 422, 429, 500, 503];
    let answers: Vec<(u16, &str)> = codes.iter().map(|&c| (c, "")).collect();
    let (url, seen) = stub(&answers);
    let s = Server::new(&url, None).unwrap();
    for c in codes {
        assert!(
            matches!(s.transcribe(&clip(), None), Err(Error::Retry(_))),
            "{c}"
        );
    }
    seen.join().unwrap();
}

#[test]
fn a_server_that_is_down_keeps_the_clip() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let s = Server::new(&format!("http://127.0.0.1:{port}/v1"), None).unwrap();
    assert!(matches!(s.transcribe(&clip(), None), Err(Error::Retry(_))));
}

#[test]
fn a_retry_then_an_answer_is_a_success() {
    let (url, seen) = stub(&[(503, ""), (200, r#"{"text":"ok"}"#)]);
    let s = Server::new(&url, None).unwrap();
    assert!(matches!(s.transcribe(&clip(), None), Err(Error::Retry(_))));
    assert_eq!(s.transcribe(&clip(), None), Ok("ok".into()));
    assert_eq!(seen.join().unwrap().len(), 2);
}

#[test]
fn a_bad_answer_keeps_the_clip() {
    let (url, seen) = stub(&[(200, "not json"), (200, "{}")]);
    let s = Server::new(&url, None).unwrap();
    for _ in 0..2 {
        assert!(matches!(s.transcribe(&clip(), None), Err(Error::Retry(_))));
    }
    seen.join().unwrap();
}

#[test]
fn the_url_and_name_are_checked_and_saved_as_one_line() {
    assert!(Server::new("ftp://stt.example.com", None).is_err());
    assert!(Server::new("https://user:pw@stt.example.com", None).is_err());
    assert!(Server::new("http://stt.example.com/v1 x", None).is_err());
    assert!(Server::new("https://stt.example.com", Some("a b")).is_err());
    assert!(Server::new("https://stt.example.com", Some("")).is_err());
    assert!(Server::new("https://stt.example.com/v1?key=x", None).is_err());
    let s = Server::new("https://stt.example.com/v1/", Some("large-v3")).unwrap();
    assert_eq!(s.line(), "https://stt.example.com/v1 large-v3");
    assert_eq!(Server::from_line(&s.line()), Ok(s));
    assert_eq!(
        Server::from_line("http://127.0.0.1:8080").unwrap().line(),
        "http://127.0.0.1:8080"
    );
    assert!(
        Server::from_line("")
            .unwrap_err()
            .to_string()
            .contains("ozen model")
    );
    assert!(Server::from_line("http://a b c").is_err());
}

#[test]
fn an_error_never_shows_the_password() {
    for url in [
        "https://user:hunter 2@stt.example.com",
        "https://user:hunter2@host:99999",
        "ftp://user:hunter2@stt.example.com",
    ] {
        let e = Server::new(url, None).unwrap_err();
        assert!(!e.to_string().contains("hunter"), "{e}");
        assert!(!format!("{e:?}").contains("hunter"), "{e:?}");
    }
    assert_eq!(redact("https://user:pa ss/w?x#y@host/v1"), "https://***");
    assert_eq!(redact("user:pw@http://host"), "***@http://host");
    assert_eq!(redact("https://host/a@b"), "https://***@b");
    assert_eq!(
        redact("https://stt.example.com/v1"),
        "https://stt.example.com/v1"
    );
}

#[test]
fn an_error_never_shows_the_query() {
    for url in [
        "https://stt.example.com/v1?api_key=hunter 2",
        "https://host:99999/v1?api_key=hunter2",
        "ftp://stt.example.com/v1#hunter2",
        "ftp://stt.example.com/v1?email=a@b.com&api_key=hunter2",
        "ftp://user:pw@stt.example.com/v1?api_key=hunter2",
    ] {
        let e = Server::new(url, None).unwrap_err();
        assert!(!e.to_string().contains("hunter"), "{e}");
        assert!(!format!("{e:?}").contains("hunter"), "{e:?}");
    }
    assert_eq!(redact("https://host/v1?key=x#y"), "https://host/v1?***");
    assert_eq!(redact("https://u:p@host/v1#x"), "https://***@host/v1#***");
    assert_eq!(redact("host/v1?next=http://x"), "host/v1?***");
}
