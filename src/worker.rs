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
/// (text, language) from the worker, or None to decode here: no worker set, it is down, or it declined the clip.
pub fn decode(clip: &[f32], prompt: &str, lang: &str) -> Option<(String, String)> {
    let cfg: Value = serde_json::from_slice(&std::fs::read(CONFIG).ok()?).ok()?;
    let url = cfg["url"].as_str()?;
    if DOWN.lock().ok()?.is_some_and(|t| t.elapsed() < RETRY) {
        return None;
    }
    if !lan_url(url) {
        eprintln!(
            "worker.json: {url} is not a LAN address (a private IP, localhost or a .local name); decoding here"
        );
        *DOWN.lock().ok()? = Some(Instant::now());
        return None;
    }
    match post(url, cfg["key"].as_str().unwrap_or(""), clip, prompt, lang) {
        Ok(r) => r,
        Err(e) => {
            eprintln!(
                "worker at {url} {e}. Decoding here for {} s.",
                RETRY.as_secs()
            );
            *DOWN.lock().ok()? = Some(Instant::now());
            None
        }
    }
}

/// The worker gets the recorder's audio and key over plain HTTP, so the URL must name this LAN: a private or
/// link-local IPv4 or IPv6 address, loopback, or a `.local` / `localhost` name. Anything else is refused.
pub fn lan_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("");
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if port.parse::<u16>().is_ok() => h,
        _ => authority,
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_private() || a.is_loopback() || a.is_link_local(),
        Ok(std::net::IpAddr::V6(a)) => {
            let first = a.segments()[0];
            a.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
        Err(_) => false,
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
        .map_err(|e| format!("did not answer ({e}); is it on, and on this network?"))?;
    match res.status().as_u16() {
        200 => {
            let text = res
                .body_mut()
                .read_to_string()
                .map_err(|_| "answered, but the answer could not be read".to_string())?;
            let v: Value = serde_json::from_str(&text)
                .map_err(|_| "sent an answer Ozen cannot read".to_string())?;
            match (v["text"].as_str(), v["lang"].as_str()) {
                (Some(t), Some(l)) => Ok(Some((t.into(), l.into()))),
                _ => Err("sent an answer Ozen cannot read".into()),
            }
        }
        422 => Ok(None),
        403 => Err("refused the clip: the key in worker.json does not match the worker's OZEN_WORKER_KEY, or this Mac is not on its network".into()),
        s => Err(format!("answered with HTTP {s}")),
    }
}
#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
