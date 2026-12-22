//! Whisper on another computer on the local network (#216). With `worker.json` ({"url": "http://host:port", "key":
//! "..."}) in the data dir, the live transcriber sends each clip to that worker (worker/ozen_worker.py) instead of
//! decoding it here, and decodes here whenever the worker fails or can't take the clip. Read per clip, so writing or
//! deleting the file switches the worker on or off without restarting the transcriber.
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};
const CONFIG: &str = "worker.json";
const TIMEOUT: Duration = Duration::from_secs(60); // a 30s clip with every temperature fallback on a slow worker
const RETRY: Duration = Duration::from_secs(60); // after a failure, decode here this long before trying again
static DOWN: Mutex<Option<Instant>> = Mutex::new(None);

/// The backoff state. A poisoned lock (a panic while it was held) still returns its value: the worker must not be skipped silently.
fn down_lock() -> std::sync::MutexGuard<'static, Option<Instant>> {
    DOWN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// The recorder's worker state, for `ozen health` (another process): `up`, `down <time> <error>` or `declined`.
const STATUS: &str = "worker.status";

/// (text, language) from the worker, or None to decode here: no worker set, it is down, or it declined the clip.
pub fn decode(clip: &[f32], prompt: &str, lang: &str) -> Option<(String, String)> {
    if down_lock().is_some_and(|t| t.elapsed() < RETRY) {
        return None; // after a failure, the worker is skipped for a minute: no repeated log line per clip
    }
    let bytes = match std::fs::read(CONFIG) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None, // no worker.json: the worker is off
        Err(_) => {
            fail(
                "worker.json cannot be read; check its file permissions, or recreate it from the README example",
            );
            return None;
        }
    };
    if let Some(problem) = config_problem(&bytes) {
        fail(problem);
        return None;
    }
    let Ok(cfg) = serde_json::from_slice::<Value>(&bytes) else {
        return None;
    };
    let (Some(url), Some(key)) = (cfg["url"].as_str(), cfg["key"].as_str()) else {
        return None;
    };
    match post(url, key, clip, prompt, lang) {
        Ok(Some(r)) => {
            set_status("up");
            Some(r)
        }
        Ok(None) => {
            set_status("declined");
            None
        }
        Err(e) => {
            fail(&e);
            None
        }
    }
}

/// A worker failure: say so once, start the backoff, and record it for `ozen health`.
fn fail(reason: &str) {
    eprintln!(
        "worker: {reason}; this Mac decodes it instead for {} s",
        RETRY.as_secs()
    );
    *down_lock() = Some(Instant::now());
    let time = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string();
    set_status(&format!("down {time} {}", reason.replace('\n', " ")));
}

fn set_status(line: &str) {
    set_status_at(std::path::Path::new(STATUS), line);
}

/// Writes the status line. When that fails, the old line is removed, so `ozen health` never shows a state that is no longer true.
fn set_status_at(path: &std::path::Path, line: &str) -> bool {
    match std::fs::write(path, format!("{line}\n")) {
        Ok(()) => true,
        Err(_) => {
            let _ = std::fs::remove_file(path);
            eprintln!(
                "worker: could not save the worker state in the Ozen data folder (the one with chunks/); check that it is writable"
            );
            false
        }
    }
}

/// The line `ozen health` prints for the worker, from whether worker.json exists and the recorder's last status.
pub fn health_line(configured: bool, status: &str) -> String {
    if !configured {
        return "worker: off".into();
    }
    let mut parts = status.trim().splitn(3, ' ');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("up"), _, _) => "worker: up".into(),
        (Some("down"), Some(time), Some(error)) => format!("worker: down since {time}: {error}"),
        (Some("declined"), _, _) => "worker: declined a clip that was not Hebrew".into(),
        _ => "worker: set, no clip sent yet".into(),
    }
}

/// The worker line of `ozen health`.
pub fn health() -> String {
    match std::fs::read(CONFIG) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "worker: off".into(),
        Err(_) => "worker: worker.json cannot be read; check its file permissions, or recreate it from the README example".into(),
        Ok(bytes) => match config_problem(&bytes) {
            Some(problem) => format!("worker: {problem}"),
            None => {
                let mtime = |path: &str| std::fs::metadata(path).and_then(|m| m.modified()).ok();
                let status = if status_is_stale(mtime(CONFIG), mtime(STATUS)) {
                    String::new() // worker.json changed after the last clip: its status is not about this address
                } else {
                    std::fs::read_to_string(STATUS).unwrap_or_default()
                };
                health_line(true, &status)
            }
        },
    }
}

/// The status is older than worker.json, so it describes an earlier address or key.
pub fn status_is_stale(
    config: Option<std::time::SystemTime>,
    status: Option<std::time::SystemTime>,
) -> bool {
    matches!((config, status), (Some(c), Some(s)) if c > s)
}

/// What is wrong with worker.json, in the words the user sees, or None when it has a url and a key.
pub fn config_problem(bytes: &[u8]) -> Option<&'static str> {
    let Ok(cfg) = serde_json::from_slice::<Value>(bytes) else {
        return Some("worker.json is not valid JSON; see the example in the README");
    };
    let Some(url) = cfg["url"].as_str() else {
        return Some("worker.json has no url; add {\"url\": \"http://<address>:8790\"}");
    };
    if !lan_url(url) {
        return Some(
            "the address in worker.json is not on this network (use a private IP, localhost or a .local name)",
        );
    }
    if cfg["key"].as_str().is_none() {
        return Some(
            "worker.json has no key; add {\"key\": \"<the key the worker was started with>\"}",
        );
    }
    None
}

/// The worker gets the recorder's audio and key over plain HTTP, so the URL must name this LAN: a private or
/// link-local IPv4 or IPv6 address, loopback, or a `.local` / `localhost` name. Anything else is refused.
pub fn lan_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return false;
    }
    match parsed.host() {
        Some(url::Host::Ipv4(a)) => a.is_private() || a.is_loopback() || a.is_link_local(),
        Some(url::Host::Ipv6(a)) => {
            let first = a.segments()[0];
            a.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
        Some(url::Host::Domain(d)) => {
            let d = d.to_ascii_lowercase();
            d == "localhost" || d.ends_with(".local")
        }
        None => false,
    }
}

/// A transport failure in plain words: the kind only, never the URL or the key.
fn transport_kind(e: &ureq::Error) -> &'static str {
    match e {
        ureq::Error::Timeout(_) => "timed out",
        ureq::Error::HostNotFound => "address not found",
        ureq::Error::ConnectionFailed => "connection failed",
        ureq::Error::Io(_) => "network error",
        _ => "request failed",
    }
}

/// POST /decode: 16 kHz mono f32 little-endian samples, prompt and language in the query, the key in a header.
/// 200 → {"text", "lang"}; 422 → the worker declines (a language it doesn't run): Ok(None), decode here.
/// Any other answer is an Err whose text reads after the worker's URL, for the log line.
fn post(
    url: &str,
    key: &str,
    clip: &[f32],
    prompt: &str,
    lang: &str,
) -> Result<Option<(String, String)>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .timeout_connect(Some(Duration::from_secs(2)))
        .http_status_as_error(false)
        .build()
        .into();
    let body: Vec<u8> = clip.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut res = agent
        .post(format!("{}/decode", url.trim_end_matches('/')))
        .header("x-ozen-key", key)
        .query("prompt", prompt)
        .query("lang", lang)
        .send(&body[..])
        .map_err(|e| {
            format!(
                "did not answer ({}): check the worker is running, and that this Mac and the worker are on the same network",
                transport_kind(&e)
            )
        })?;
    let status = res.status().as_u16();
    match status {
        200 => {
            let text = res.body_mut().read_to_string().map_err(|e| {
                format!(
                    "the worker's answer could not be read ({}); update the worker or Ozen",
                    transport_kind(&e)
                )
            })?;
            let unreadable =
                "the worker sent an answer Ozen does not understand; update the worker or Ozen";
            let v: Value = serde_json::from_str(&text).map_err(|_| unreadable.to_string())?;
            match (v["text"].as_str(), v["lang"].as_str()) {
                (Some(t), Some(l)) => Ok(Some((t.into(), l.into()))),
                _ => Err(unreadable.into()),
            }
        }
        422 => Ok(None),
        _ => {
            // Only the worker's own replies are shown; any other server (a proxy, a web page) gets a plain sentence.
            let own = matches!(status, 400 | 403 | 404 | 411 | 500);
            let reason = res.body_mut().read_to_string().unwrap_or_default();
            let reason = reason.trim();
            Err(if own && !reason.is_empty() {
                format!("the worker could not finish the clip: {reason}")
            } else if own {
                "the worker could not finish the clip; check the worker's window for an error"
                    .into()
            } else {
                "the worker sent an unexpected reply; check that the address in worker.json is an Ozen worker".into()
            })
        }
    }
}
#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
