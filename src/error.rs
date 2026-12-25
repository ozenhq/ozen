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

/// A second `ozen app` in the same folder: the first one holds `.app.lock`.
#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
pub struct AppRunning;

#[cfg(not(target_os = "macos"))]
impl fmt::Display for AppRunning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ozen app is already running in this folder: use its panel, or stop it first")
    }
}

#[cfg(not(target_os = "macos"))]
impl std::error::Error for AppRunning {}

/// The Windows tray icon could not be made. The panel still runs at its URL.
#[cfg(windows)]
#[derive(Debug)]
pub struct NoTray(pub String);

#[cfg(windows)]
impl fmt::Display for NoTray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no tray icon, the panel still runs: {}", self.0)
    }
}

#[cfg(windows)]
impl std::error::Error for NoTray {}
