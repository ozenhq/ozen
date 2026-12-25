//! The crate's typed errors. Each message is defined here once (the rest of the crate's String errors: #237).
use std::fmt;

/// A command or feature that only works on macOS, asked for on another system. The field names it.
#[derive(Debug)]
pub struct Unsupported<'a>(pub &'a str);

impl fmt::Display for Unsupported<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: macOS only, not supported on this system yet. Run it on a Mac, or follow \
             https://github.com/ozenhq/ozen/issues/215",
            self.0
        )
    }
}

impl std::error::Error for Unsupported<'_> {}

impl From<Unsupported<'_>> for String {
    fn from(e: Unsupported<'_>) -> String {
        e.to_string()
    }
}

/// A process that a stop or pause did not reach.
#[derive(Debug)]
pub struct StopFailed(pub u32);

impl fmt::Display for StopFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not stop ozen process {}: it may have exited already, or this user may not stop it. \
             Check the system's process list",
            self.0
        )
    }
}

impl std::error::Error for StopFailed {}

/// The Windows recorder is built with the rest of the crate; `cargo build --release` builds it.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only the non-macOS app_bundle reports it
#[derive(Debug)]
pub struct RecNotBuilt;

impl fmt::Display for RecNotBuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the recorder is not built: run cargo build --release")
    }
}

impl std::error::Error for RecNotBuilt {}

/// The disk's free space is read with `df`, which Windows lacks.
#[derive(Debug)]
pub struct NoDiskCheck;

impl fmt::Display for NoDiskCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("low-disk warning is off on Windows: watch the free space yourself")
    }
}

impl std::error::Error for NoDiskCheck {}

/// A folder could not go on the PATH of `program`; it runs with the inherited one.
#[derive(Debug)]
pub struct PathNotExtended<'a>(pub &'a str, pub std::env::JoinPathsError);

impl fmt::Display for PathNotExtended<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: PATH not extended, keeping the inherited one: {}",
            self.0, self.1
        )
    }
}

impl std::error::Error for PathNotExtended<'_> {}

/// Why a speech server the user set can't be used.
#[derive(Debug, PartialEq)]
pub enum BadServer {
    Space(String),
    NotUrl(String, url::ParseError),
    Scheme(String),
    UserInfo,
    Query,
    ModelName,
    NameWithoutUrl,
    NoneSaved,
    SavedShape,
    KeyOverHttp,
}

impl fmt::Display for BadServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Space(url) => write!(f, "the server URL {url} has a space in it"),
            Self::NotUrl(url, e) => write!(f, "{url} is not a URL: {e}"),
            Self::Scheme(url) => write!(f, "{url} must start with http:// or https://"),
            Self::UserInfo => f.write_str(
                "the server URL must not hold a user name or password; the key goes in OZEN_STT_KEY",
            ),
            Self::Query => f.write_str("the server URL must not hold a `?` or `#` part"),
            Self::ModelName => f.write_str("the model name must be one word"),
            Self::NameWithoutUrl => f.write_str("a model name goes with a server URL"),
            Self::NoneSaved => f.write_str("no server saved: run ozen model <url> [name] first"),
            Self::SavedShape => f.write_str("the saved server must be `<url> [name]`"),
            Self::KeyOverHttp => f.write_str(
                "OZEN_STT_KEY is not sent over plain http:// to another machine; use https://",
            ),
        }
    }
}

impl std::error::Error for BadServer {}

impl From<BadServer> for String {
    fn from(e: BadServer) -> String {
        e.to_string()
    }
}

/// Why the Windows recorder can't capture. Each message says what to do; `ozen health` shows it.
#[allow(dead_code)] // only the Windows recorder (rec.exe) builds these
#[derive(Debug)]
pub enum CaptureError<'a> {
    /// The Windows privacy setting blocks the microphone.
    MicDenied,
    /// One source ("mic", "call" or "local") failed; the second field is Windows' reason.
    Source(&'a str, String),
    /// The chunk folder could not be made.
    ChunkDir(&'a str, std::io::Error),
}

impl fmt::Display for CaptureError<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MicDenied => f.write_str(
                "microphone access is off: allow it in Settings > Privacy & security > Microphone",
            ),
            Self::Source(tag, why) => write!(
                f,
                "{} could not be recorded ({why}). {}",
                match *tag {
                    "mic" => "your microphone",
                    "call" => "the call audio",
                    _ => "the computer audio",
                },
                if *tag == "mic" {
                    "Check the device in Settings > System > Sound"
                } else {
                    "Press Pause, then Start"
                }
            ),
            Self::ChunkDir(dir, why) => write!(
                f,
                "can't make the recording folder {dir} ({why}). Check that it is writable"
            ),
        }
    }
}

impl std::error::Error for CaptureError<'_> {}
