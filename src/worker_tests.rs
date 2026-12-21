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
            .contains("403")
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
