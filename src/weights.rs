//! Model files: the copy another tool already downloaded, else ours under models/.
use std::path::{Path, PathBuf};
use std::process::Command;

/// Fetch `url` to `path` once.
pub fn fetch(path: &Path, url: &str) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let part = path.with_extension("part");
    let ok = Command::new("curl")
        .args(["-sfL", "--retry", "3", "-o"])
        .arg(&part)
        .arg(url)
        .status()
        .is_ok_and(|s| s.success());
    if !ok || std::fs::rename(&part, path).is_err() {
        let _ = std::fs::remove_file(&part);
        return Err(format!("download {url} failed"));
    }
    Ok(())
}

/// The folder with a Hugging Face model's `files`: the hub cache if it has them all, else downloaded to `dir`.
pub fn model_dir(dir: &str, repo: &str, files: &[&str]) -> Result<PathBuf, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let hub = Path::new(&home).join(format!(
        ".cache/huggingface/hub/models--{}/snapshots",
        repo.replace('/', "--")
    ));
    for snap in std::fs::read_dir(hub).into_iter().flatten().flatten() {
        if files.iter().all(|f| snap.path().join(f).exists()) {
            return Ok(snap.path());
        }
    }
    let dir = Path::new(dir).join(repo.replace('/', "--"));
    for f in files {
        fetch(
            &dir.join(f),
            &format!("https://huggingface.co/{repo}/resolve/main/{f}"),
        )?;
    }
    Ok(dir)
}
