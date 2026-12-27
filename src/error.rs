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

/// The Windows recorder ships in the release zip; `cargo build --release` builds it from source.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only the non-macOS app_bundle reports it
#[derive(Debug)]
pub struct RecNotBuilt;

impl fmt::Display for RecNotBuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "the recorder is not built (no target\\release\\rec.exe): unpack the release zip again, or run cargo build --release",
        )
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

// A file of its own, for the line limit.
#[path = "error/bad_server.rs"]
mod bad_server;
#[allow(unused_imports)] // the stubs that include this module use only `Unsupported`
pub(crate) use bad_server::{BadServer, redact};

/// What `ozen app` says when something fails: to the terminal, the panel (as the reply body) and the tray.
#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
pub enum App {
    /// A second `ozen app` in the same folder: the first one holds `.app.lock`.
    Running,
    Lock(std::io::Error),
    Listen(std::io::Error),
    AddressNotShown(std::io::Error),
    /// (the status code, the cause)
    ReplyNotSent(u16, std::io::Error),
    /// ShellExecuteW's code. Never the URL: it holds the token.
    #[cfg(windows)]
    NoBrowser(usize),
    Forbidden,
    Unauthorized,
    NotFound,
    BadModel,
    ModelName,
    /// A line id that is not a line in lines.jsonl.
    BadId,
    /// A tag request that is not {"id", "name"} or {"ignore", "all"}.
    BadTag,
    /// A record mode that is not "always" or "meetings".
    BadMode,
    /// The record mode file cannot be written: the mode stays as it was.
    ModeFile,
    /// The record mode file cannot be read: (the reason).
    ModeRead(Option<String>),
    /// An automatic start or stop failed: (the verb, the reason).
    AutoCommand(&'static str, Option<String>),
    /// A check that automatic recording makes failed: (the command, the reason).
    AutoCheck(&'static str, Option<String>),
    /// A name or a text over its limit (in characters), or with a control character.
    TooLong(&'static str, usize),
    /// "Ignore all" asked for a named speaker: only an unnamed speaker has that entry.
    NoIgnoreAll,
    /// The line's audio is not kept: the CLI's sentence (`clips::ClipError::NoClip`).
    NoClip(String),
    /// The line's audio could not be made or read: the cause goes to the terminal.
    ClipFailed,
    /// lines.jsonl exists but cannot be read: nothing is changed.
    LinesFile,
    /// tags.json exists but cannot be read or is not JSON: no tag is saved.
    TagsFile,
    /// tags.json could not be written.
    Save,
    /// The tag was saved, but `ozen retrain` failed: the cause goes to the terminal.
    Retrain,
    /// The named `ozen` command could not run or did not succeed. The cause goes to the terminal.
    Command(String),
    /// A fix request that is not {"id", "text"} with a text: a bad request must never remove a fix.
    BadFix,
    /// fixes.json exists but cannot be read or is not JSON: no fix is saved.
    FixesFile,
    /// `ozen fix` did not finish. The cause goes to the terminal.
    Fix,
}

#[cfg(not(target_os = "macos"))]
pub const NO_REASON: &str = "the window where `ozen app` runs has the details"; // the panel page uses it too
#[cfg(not(target_os = "macos"))]
fn why_of(why: &Option<String>) -> &str {
    why.as_deref()
        .filter(|w| !w.trim().is_empty())
        .unwrap_or(NO_REASON)
}

#[cfg(not(target_os = "macos"))]
impl fmt::Display for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Running => f.write_str(
                "ozen app is already running in this folder: use its panel, or stop it first",
            ),
            Self::Lock(e) => write!(
                f,
                "ozen app could not start: .app.lock: {e}. Check that you can write in the ozen folder"
            ),
            Self::Listen(e) => write!(
                f,
                "ozen app could not start: it cannot listen on 127.0.0.1: {e}. Check your firewall"
            ),
            Self::AddressNotShown(e) if cfg!(windows) => {
                write!(f, "the panel address was not written ({e}): open it from the tray icon")
            }
            Self::AddressNotShown(e) => write!(
                f,
                "ozen app stopped: its address was not written ({e}). Run it again with its output open"
            ),
            Self::ReplyNotSent(code, e) => write!(f, "the reply with status {code} was not sent: {e}"),
            #[cfg(windows)]
            Self::NoBrowser(code) => write!(f, "could not open the browser (code {code})"),
            Self::Forbidden => {
                f.write_str("Ozen refused this address: open the exact URL that `ozen app` printed")
            }
            Self::Unauthorized => f.write_str(
                "This page is from another run of Ozen: open the URL that `ozen app` printed last",
            ),
            Self::NotFound => f.write_str("Ozen has no such page"),
            Self::BadModel => f.write_str(
                "Ozen did not understand that model choice: pick a listed model, or an http(s) URL",
            ),
            Self::ModelName => f.write_str("the model name must be one word"),
            Self::BadId => {
                f.write_str(
                    "Ozen does not show this line: it may have been deleted or hidden. Pick a line in the transcript again",
                )
            }
            Self::BadTag => f.write_str("Ozen did not understand that tag request"),
            Self::BadMode => f.write_str("Ozen did not understand that record mode: pick Always or Meetings"),
            Self::ModeFile => f.write_str(
                "Ozen could not save the record mode, so it did not change: check that the data folder is writable",
            ),
            Self::ModeRead(why) => write!(
                f,
                "Ozen could not read the record mode file: {}. Nothing starts or stops by itself. Check the file's permissions, or pick the mode again",
                why_of(why)
            ),
            Self::AutoCommand(verb, why) => write!(
                f,
                "Automatic {verb} failed: {}. Fix the cause, or use the panel's buttons to {verb}",
                why_of(why)
            ),
            Self::AutoCheck(what, why) => write!(
                f,
                "Automatic recording could not check {what}: {}. Nothing starts or stops by itself. Fix the cause; Ozen checks again every 2 seconds",
                why_of(why)
            ),
            Self::TooLong(what, limit) => write!(
                f,
                "a {what} can have up to {limit} characters, with no line breaks or control characters"
            ),
            Self::NoIgnoreAll => {
                f.write_str("only an unnamed speaker has lines to ignore all at once")
            }
            Self::NoClip(why) => f.write_str(why),
            Self::ClipFailed => {
                write!(f, "Ozen could not make the audio of this line: {NO_REASON}")
            }
            Self::LinesFile => f.write_str(
                "Ozen could not read lines.jsonl: check that the file can be read, then try again",
            ),
            Self::TagsFile => f.write_str(
                "Ozen could not read tags.json, so the tag was not saved: check that the file is readable JSON",
            ),
            Self::Save => f.write_str(
                "Ozen could not save the tag: check that the ozen folder can be written",
            ),
            Self::Retrain => write!(f, "The tag is saved, but retraining failed: {NO_REASON}"),
            Self::Command(name) => write!(f, "`ozen {name}` did not work: {NO_REASON}"),
            Self::BadFix => f.write_str("Ozen did not understand that fix request"),
            Self::FixesFile => f.write_str(
                "Ozen could not read fixes.json, so the text was not changed: check that the file is readable JSON",
            ),
            Self::Fix => write!(
                f,
                "Fixing the text did not finish: check the line in the transcript, then save it again; {NO_REASON}"
            ),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl std::error::Error for App {}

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

/// Pause or Stop could not write the file that asks the Windows recorder to stop.
#[derive(Debug)]
pub struct StopNotAsked(pub std::io::Error);

impl fmt::Display for StopNotAsked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the recorder is still recording: can't write .rec-stop: {}. Check that the ozen folder is writable",
            self.0
        )
    }
}

impl std::error::Error for StopNotAsked {}

/// A file or folder in the ozen folder could not be created, opened or locked.
#[derive(Debug)]
pub struct FolderWrite(pub &'static str, pub std::io::Error);

impl fmt::Display for FolderWrite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ozen could not write {} in its folder ({}): check that you can write there, then try again",
            self.0, self.1
        )
    }
}

impl std::error::Error for FolderWrite {}

/// A data file that exists but cannot be read or parsed, met by a writer: nothing is written over it.
#[derive(Debug)]
pub struct BadRead(pub &'static str, pub std::io::Error);

impl fmt::Display for BadRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} could not be read, so it is not changed: {}. Repair or restore the file, then try again.",
            self.0, self.1
        )
    }
}

impl std::error::Error for BadRead {}

/// The log line of a reader that goes on with an unreadable data file read as empty.
#[derive(Debug)]
pub struct ReadAsEmpty<'a>(pub &'a str, pub std::io::Error);

impl fmt::Display for ReadAsEmpty<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "file={} could not be read, read as empty: {}",
            self.0, self.1
        )
    }
}

impl std::error::Error for ReadAsEmpty<'_> {}

/// The panel's words for an unreadable data file. The raw cause goes to the log, not to the page.
#[derive(Debug)]
pub struct Unshown(pub &'static str);

impl fmt::Display for Unshown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} could not be read, so what it holds is missing here. Repair or restore the file. \
             To see the cause, run `ozen transcript` in a terminal.",
            self.0
        )
    }
}

impl std::error::Error for Unshown {}

/// The 1-based numbers of lines that are not JSON objects, the first ten.
fn line_list(lines: &[usize]) -> String {
    let first: Vec<String> = lines.iter().take(10).map(usize::to_string).collect();
    let more = if lines.len() > 10 { ", ..." } else { "" };
    let s = if lines.len() == 1 { "" } else { "s" };
    format!("line{s} {}{more}", first.join(", "))
}

/// Rows of a JSONL file that a reader leaves out. They stay in the file.
#[derive(Debug)]
pub struct BadRows<'a>(pub &'a str, pub &'a [usize]);

impl fmt::Display for BadRows<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} could not be read and left out. Repair the file; nothing is removed from it.",
            self.0,
            line_list(self.1)
        )
    }
}

impl std::error::Error for BadRows<'_> {}

/// A merge met rows it cannot parse in the file it would rewrite, so it keeps the file as it is.
#[derive(Debug)]
pub struct UnmergedRows<'a>(pub &'a str, pub &'a [usize]);

impl fmt::Display for UnmergedRows<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} could not be read, so it is not changed. Repair the file, then merge again.",
            self.0,
            line_list(self.1)
        )
    }
}

impl std::error::Error for UnmergedRows<'_> {}

/// Start or stop came while the last recorder had not exited yet.
#[derive(Debug)]
pub struct StillStopping;

impl fmt::Display for StillStopping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the recorder is still stopping: try again in a few seconds")
    }
}

impl std::error::Error for StillStopping {}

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
