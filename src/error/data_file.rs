//! Why a data file cannot be read, or a row of it (issue #269).
use std::fmt;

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
