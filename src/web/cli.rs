//! Runs the ozen CLI for the panel: the commands its buttons, its tag and fix requests, and its watcher use.
use crate::error;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::process::{Command, Stdio};

/// The output of one `ozen` command. Both streams go to temp files: a detached child (`ozen start`) would
/// hold a pipe open on Windows.
pub(super) struct Out {
    pub(super) ok: bool,
    pub(super) out: String,
    pub(super) err: String,
}

impl Out {
    /// The CLI's warning or error (stderr). A failed command with no stderr says what it printed.
    pub(super) fn message(&self) -> String {
        let text = if !self.ok && self.err.trim().is_empty() {
            &self.out
        } else {
            &self.err
        };
        text.trim().to_string()
    }

    /// Why the command failed: its message. None when there is none, or when it is a crash's text.
    pub(super) fn reason(&self) -> Option<String> {
        let text = self.message();
        (!text.is_empty() && !text.contains("panicked")).then_some(text)
    }
}

/// Runs this binary with fixed arguments. No shell, stdin closed.
pub(super) fn ozen_run(args: &[&str]) -> io::Result<Out> {
    let mut out = tempfile::tempfile()?;
    let mut err = tempfile::tempfile()?;
    let status = Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(err.try_clone()?)
        .status()?;
    Ok(Out {
        ok: status.success(),
        out: read_back(&mut out)?,
        err: read_back(&mut err)?,
    })
}

/// The trimmed stdout of a command that must succeed; its stderr is the error.
pub(super) fn read(args: &[&str]) -> io::Result<String> {
    let out = ozen_run(args)?;
    if out.ok {
        Ok(out.out.trim().to_string())
    } else {
        Err(io::Error::other(error::App::ChildFailed(out.message())))
    }
}

fn read_back(f: &mut File) -> io::Result<String> {
    f.seek(SeekFrom::Start(0))?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}
