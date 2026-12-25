//! The lock on lines.jsonl that the transcriber, `ozen mcp` (its rewrites) and merges share. On Unix it is an
//! exclusive lock on the file itself: `ozen mcp` swaps in a rewritten file while it holds the lock, so a lock won
//! on a swapped-out file is retried on the current one. Elsewhere a lock on the file would block readers (Windows
//! locks are mandatory), so the lock is taken on `lines.jsonl.lock` beside it.
#[cfg(unix)]
use crate::platform::file_id;
#[cfg(unix)]
use std::fs;
use std::fs::{File, OpenOptions};
use std::io;

const LINES: &str = "lines.jsonl"; // every transcript line with its voiceprint; the panel tags these

/// lines.jsonl open for reading and appending, under the lock. The lock lasts as long as this value.
pub(crate) struct Locked {
    file: File,
    _sidecar: Option<File>,
}

impl std::ops::Deref for Locked {
    type Target = File;
    fn deref(&self) -> &File {
        &self.file
    }
}

impl std::ops::DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.file
    }
}

fn open() -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(LINES)
}

#[cfg(unix)]
pub(crate) fn locked() -> io::Result<Locked> {
    loop {
        let file = open()?;
        file.lock()?;
        let current = fs::metadata(LINES).ok().and_then(|m| file_id(&m));
        if current.is_some() && current == file.metadata().ok().and_then(|m| file_id(&m)) {
            return Ok(Locked {
                file,
                _sidecar: None,
            });
        }
    }
}

#[cfg(not(unix))]
pub(crate) fn locked() -> io::Result<Locked> {
    let sidecar = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(format!("{LINES}.lock"))?;
    sidecar.lock()?;
    Ok(Locked {
        file: open()?,
        _sidecar: Some(sidecar),
    })
}
