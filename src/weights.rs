//! Model files: from the Hugging Face cache, which other tools share, or an earlier copy under models/.
use hf_hub::api::sync::ApiBuilder;
use hf_hub::{Cache, Repo, RepoType};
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

/// `file` of `repo` at `rev` in the Hugging Face cache (`HF_HOME`, else ~/.cache/huggingface), downloaded
/// there if missing. hf-hub resumes a cut-off download and only then moves it into place.
fn hub_file(repo: &str, rev: &str, file: &str) -> Result<PathBuf, String> {
    let id = Repo::with_revision(repo.into(), RepoType::Model, rev.into());
    if let Some(path) = Cache::from_env().repo(id.clone()).get(file) {
        return Ok(path);
    }
    ApiBuilder::from_env()
        .with_token(None) // every model here is public; a stale saved token must not fail the download
        .with_progress(false)
        .with_retries(3)
        .build()
        .and_then(|api| api.repo(id).download(file))
        .map_err(|e| format!("download {repo}/{file} failed: {e}"))
}

/// `local` if an earlier version downloaded it there, else the Hugging Face cache.
pub fn local_or_hub(local: PathBuf, repo: &str, rev: &str, file: &str) -> Result<PathBuf, String> {
    if local.exists() {
        return Ok(local);
    }
    hub_file(repo, rev, file)
}

/// The folder with a Hugging Face model's `files`: the hub cache if it has them all, else the copy an
/// earlier version downloaded to `dir`, else downloaded to the hub cache.
pub fn model_dir(dir: &str, repo: &str, files: &[&str]) -> Result<PathBuf, String> {
    let cached = Cache::from_env().repo(Repo::model(repo.into()));
    let local = Path::new(dir).join(repo.replace('/', "--"));
    if !files.iter().all(|f| cached.get(f).is_some())
        && files.iter().all(|f| local.join(f).exists())
    {
        return Ok(local);
    }
    let mut folder = local;
    // Twice: a download can move `main` to a newer commit, which then lacks the files already cached.
    for file in files.iter().chain(files) {
        folder = hub_file(repo, "main", file)?;
        folder.pop();
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::model_dir;

    #[test]
    fn a_copy_an_earlier_version_downloaded_is_not_downloaded_again() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("ozen-test--absent");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("config.json"), "{}").unwrap();
        let got = model_dir(
            dir.path().to_str().unwrap(),
            "ozen-test/absent",
            &["config.json"],
        );
        assert_eq!(got.unwrap(), local);
    }
}
