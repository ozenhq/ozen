//! A speech-to-text server the user chose (`ozen model <url> [name]`): any server with OpenAI's
//! `/audio/transcriptions` API, such as whisper.cpp, faster-whisper, vLLM or a hosted API. Each clip's audio goes to it.
use serde_json::Value;
use std::io::Cursor;
use std::time::Duration;
use url::{Host, Url};

/// The environment variable with the server's API key. Never written to a file, a log or a command line.
pub const KEY: &str = "OZEN_STT_KEY";
const CONNECT: Duration = Duration::from_secs(10);
/// The whole request, upload and answer. A slow CPU server can take a while on a 15-second clip.
const TOTAL: Duration = Duration::from_secs(120);

/// A chosen server: its base URL (no trailing slash) and the model name it should use, if any.
#[derive(Debug, PartialEq)]
pub struct Server {
    url: Url,
    name: Option<String>,
}

/// A failed request. `Retry` keeps the clip for another try; `Skip` drops it, as any decode error does.
#[derive(Debug, PartialEq)]
pub enum Error {
    Retry(String),
    Skip(String),
}

/// The API key from `KEY`, if set. Empty counts as not set.
pub fn key() -> Option<String> {
    std::env::var(KEY)
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

impl Server {
    /// Checks a server URL (http or https, no user name or password) and an optional one-word model name.
    pub fn new(url: &str, name: Option<&str>) -> Result<Server, String> {
        if url.contains(char::is_whitespace) {
            return Err(format!("the server URL {url} has a space in it"));
        }
        let parsed = Url::parse(url.trim_end_matches('/'))
            .map_err(|e| format!("{url} is not a URL: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(format!("{url} must start with http:// or https://"));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("the server URL must not hold a user name or password; the key goes in OZEN_STT_KEY".into());
        }
        if name.is_some_and(|n| n.is_empty() || n.contains(char::is_whitespace)) {
            return Err("the model name must be one word".into());
        }
        Ok(Server {
            url: parsed,
            name: name.map(str::to_string),
        })
    }

    /// Reads a saved `<url> [name]` line.
    pub fn from_line(line: &str) -> Result<Server, String> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts[..] {
            [] => Err("no server saved: run ozen model <url> [name] first".into()),
            [url] => Server::new(url, None),
            [url, name] => Server::new(url, Some(name)),
            _ => Err("the saved server must be `<url> [name]`".into()),
        }
    }

    /// The line `from_line` reads back.
    pub fn line(&self) -> String {
        match &self.name {
            Some(name) => format!("{} {name}", self.base()),
            None => self.base(),
        }
    }

    fn base(&self) -> String {
        self.url.as_str().trim_end_matches('/').to_string()
    }

    /// https, or a loopback address: the only places the key may go.
    fn private(&self) -> bool {
        self.url.scheme() == "https"
            || match self.url.host() {
                Some(Host::Domain(d)) => d == "localhost",
                Some(Host::Ipv4(a)) => a.is_loopback(),
                Some(Host::Ipv6(a)) => a.is_loopback(),
                None => false,
            }
    }

    /// Why this server must not be used with `key`, if so: the key never goes over plain http to another machine.
    pub fn refusal(&self, key: Option<&str>) -> Option<String> {
        (key.is_some() && !self.private()).then(|| {
            "OZEN_STT_KEY is not sent over plain http:// to another machine; use https://".into()
        })
    }

    /// A warning when the audio itself would cross the network unencrypted.
    pub fn warning(&self) -> Option<String> {
        (!self.private()).then(|| {
            format!(
                "warning: {} is plain http://, so the audio travels unencrypted; use https:// if you can",
                self.base()
            )
        })
    }

    /// The text of one clip (16 kHz mono f32). `key` goes in an `Authorization: Bearer` header.
    pub fn transcribe(&self, clip: &[f32], key: Option<&str>) -> Result<String, Error> {
        if let Some(why) = self.refusal(key) {
            return Err(Error::Retry(why));
        }
        let boundary = boundary().map_err(Error::Retry)?;
        let body = self.body(clip, &boundary).map_err(Error::Skip)?;
        let mut req = agent()
            .post(format!("{}/audio/transcriptions", self.base()))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            );
        if let Some(k) = key {
            req = req.header("Authorization", format!("Bearer {k}"));
        }
        let mut res = req.send(&body[..]).map_err(classify)?;
        let text = res
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .map_err(|e| Error::Retry(format!("no answer: {e}")))?;
        let answer: Value = serde_json::from_str(&text)
            .map_err(|e| Error::Skip(format!("answer is not JSON: {e}")))?;
        answer["text"]
            .as_str()
            .map(|t| t.trim().to_string())
            .ok_or_else(|| Error::Skip("answer has no text".into()))
    }

    /// The multipart body: the clip as `file`, and `model` when a name is set.
    fn body(&self, clip: &[f32], boundary: &str) -> Result<Vec<u8>, String> {
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(&wav(clip)?);
        body.extend_from_slice(b"\r\n");
        if let Some(name) = &self.name {
            body.extend_from_slice(
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{name}\r\n")
                    .as_bytes(),
            );
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        Ok(body)
    }
}

/// 16 kHz mono 16-bit WAV of `clip`.
fn wav(clip: &[f32]) -> Result<Vec<u8>, String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cur = Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut cur, spec).map_err(|e| e.to_string())?;
        for &s in clip {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .map_err(|e| e.to_string())?;
        }
        w.finalize().map_err(|e| e.to_string())?;
    }
    Ok(cur.into_inner())
}

/// A random multipart boundary, so no byte of the audio can end the body early.
fn boundary() -> Result<String, String> {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).map_err(|e| format!("random boundary: {e}"))?;
    Ok(format!("ozen{}", data_encoding::HEXLOWER.encode(&b)))
}

/// Connection errors, 401, 403, 404, 429 and 5xx keep the clip. Any other 4xx drops it.
fn classify(e: ureq::Error) -> Error {
    match e {
        ureq::Error::StatusCode(c @ 400..=499) if !matches!(c, 401 | 403 | 404 | 429) => {
            Error::Skip(format!("server said {c}"))
        }
        ureq::Error::StatusCode(c) => Error::Retry(format!("server said {c}")),
        e => Error::Retry(format!("no answer: {e}")),
    }
}

/// Rust's HTTP client with the Mac's trust store for https, no redirects, and timeouts on connect and on the whole request.
fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(new_agent);
    &AGENT // one for the process, so a connection is reused from clip to clip
}

fn new_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(CONNECT))
        .timeout_global(Some(TOTAL))
        .max_redirects(0)
        .build()
        .into()
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
