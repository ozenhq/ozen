//! Low-disk alert for `ozen health`: warn while there's still room, before recording and
//! transcription start failing on a full disk.
use std::process::Command;

const LOW_GB: f64 = 2.0; // ~15 min of chunks is ~0.1 GB, so this leaves hours, but other apps fill disks fast

/// The alert, when the disk holding the working directory has less than `LOW_GB` free.
pub fn check() -> Option<String> {
    if !cfg!(unix) {
        no_check(); // no df on Windows
        return None;
    }
    let out = Command::new("df").args(["-k", "."]).output().ok()?;
    let gb = free_gb(&String::from_utf8_lossy(&out.stdout)).filter(|gb| *gb < LOW_GB)?;
    Some(format!(
        "Disk almost full ({gb:.1} GB free): recording and transcription stop when it runs out"
    ))
}

/// Says once per process that nothing here watches the free space.
pub(crate) fn no_check() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        eprintln!("low-disk warning is off on Windows: watch the free space yourself")
    });
}

/// Free space in GB from `df -k` output (second line, fourth column: available 1K blocks).
fn free_gb(df: &str) -> Option<f64> {
    let kb: f64 = df.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb / 1024.0 / 1024.0)
}

#[cfg(test)]
#[path = "low_disk_alert_tests.rs"]
mod tests;
