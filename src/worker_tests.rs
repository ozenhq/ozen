use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
/// A one-request worker: answers `status` + `body` and hands back the request line, headers and body it got.
fn worker(status: &str, body: &str) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let (status, body) = (status.to_string(), body.to_string());
    let h = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut head = String::new();
        loop {
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        let len: usize = head
            .lines()
            .find_map(|l| {
                l.to_lowercase()
                    .strip_prefix("content-length: ")
                    .map(|n| n.trim().parse().unwrap())
            })
            .unwrap();
        let mut got = vec![0; len];
        r.read_exact(&mut got).unwrap();
        write!(
            &s,
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        (head, got)
    });
    (url, h)
}
#[test]
fn sends_samples_prompt_and_key_and_reads_the_text() {
    let (url, h) = worker("200 OK", r#"{"text":"שלום","lang":"he"}"#);
    let r = post(&url, "k1", &[0.5, -1.0], "אופק, ozen", "he").unwrap();
    assert_eq!(r, Some(("שלום".into(), "he".into())));
    let (head, body) = h.join().unwrap();
    assert!(head.starts_with("POST /decode?"), "{head}");
    assert!(head.contains("lang=he"), "{head}");
    assert!(head.to_lowercase().contains("x-ozen-key: k1"), "{head}");
    let samples: Vec<f32> = body
        .chunks(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    assert_eq!(samples, [0.5, -1.0]);
}
#[test]
fn a_declined_clip_is_decoded_here_and_an_error_is_an_error() {
    let (url, h) = worker("422 Unprocessable Entity", "");
    assert_eq!(post(&url, "", &[0.0], "", "en").unwrap(), None);
    h.join().unwrap();
    let (url, h) = worker("403 Forbidden", "bad key");
    assert!(
        post(&url, "", &[0.0], "", "he")
            .unwrap_err()
            .contains("could not finish")
    );
    h.join().unwrap();
}
#[test]
fn nothing_listening_is_an_error() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port(); // freed on drop
    assert!(post(&format!("http://127.0.0.1:{port}"), "", &[0.0], "", "he").is_err());
}

#[test]
fn only_lan_loopback_or_local_names_are_allowed() {
    for ok in [
        "http://192.168.1.20:8790",
        "http://10.0.0.3:8790/",
        "http://172.16.5.1",
        "http://127.0.0.1:8790",
        "http://169.254.10.10:8790",
        "http://mac-studio.local:8790",
        "http://localhost:8790",
        "http://[fd00::1]:8790",
        "http://[fe80::1]:8790",
        "http://[::1]:8790",
    ] {
        assert!(lan_url(ok), "{ok} should be allowed");
    }
    for bad in [
        "http://8.8.8.8:8790",
        "http://203.0.113.7:8790",
        "http://example.com:8790",
        "http://[2001:db8::1]:8790",
        "http://user@192.168.1.20:8790",
        "http://user:secret@192.168.1.20:8790",
        "ftp://192.168.1.20",
    ] {
        assert!(!lan_url(bad), "{bad} should be refused");
    }
}

#[test]
fn health_says_off_up_down_declined_or_waiting() {
    assert_eq!(health_line(false, "up\n"), "worker: off");
    assert_eq!(health_line(true, ""), "worker: set, no clip sent yet");
    assert_eq!(health_line(true, "up\n"), "worker: up");
    assert_eq!(
        health_line(
            true,
            "down 2026-12-22T14:03:22 did not answer; check the worker is running and on this network\n"
        ),
        "worker: down since 2026-12-22T14:03:22: did not answer; check the worker is running and on this network"
    );
    assert_eq!(
        health_line(true, "declined\n"),
        "worker: declined a clip that was not Hebrew"
    );
}

#[test]
fn a_poisoned_backoff_lock_is_recovered_not_skipped() {
    let _ = std::thread::spawn(|| {
        let _held = DOWN.lock().unwrap();
        panic!("poison the lock");
    })
    .join();
    assert!(DOWN.is_poisoned());
    *down_lock() = None; // the guard is recovered: a later failure or retry still works
    assert!(down_lock().is_none());
}

#[test]
fn health_reports_a_broken_worker_json_at_once() {
    assert!(config_problem(b"{\"url\": \"http://192.168.1.2:8790\", \"key\": \"k\"}").is_none());
    assert!(
        config_problem(b"{\"key\": \"k\"}")
            .unwrap()
            .contains("no url")
    );
    assert!(
        config_problem(b"{\"url\": \"http://192.168.1.2:8790\"}")
            .unwrap()
            .contains("no key")
    );
    assert!(
        config_problem(b"not json")
            .unwrap()
            .contains("not valid JSON")
    );
}

#[test]
fn a_status_older_than_worker_json_is_not_shown() {
    use std::time::{Duration, SystemTime};
    let now = SystemTime::now();
    let earlier = now - Duration::from_secs(60);
    assert!(status_is_stale(Some(now), Some(earlier)));
    assert!(!status_is_stale(Some(earlier), Some(now)));
    assert!(!status_is_stale(None, Some(now)));
    assert!(!status_is_stale(Some(now), None));
}

#[test]
fn a_failed_status_write_returns_false() {
    let dir = std::env::temp_dir().join(format!("ozen-status-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!set_status_at(&dir, "up")); // a folder cannot be written as a status file
    std::fs::remove_dir_all(&dir).ok();
}
