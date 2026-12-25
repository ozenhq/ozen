//! The app-bundle tools (Ozen.app, codesign, the recorder's stable copy) need macOS. Off macOS each one says
//! so and fails, so the commands that use them stop with a clear error.
use crate::error::{RecNotBuilt, Unsupported};
use std::path::Path;

fn unsupported(what: &str) -> bool {
    eprintln!("{}", Unsupported(what));
    false
}

pub(crate) fn prepare(_built: &str, _bin: &str) -> bool {
    unsupported("the location helper")
}

pub(crate) fn drop_script_envs() {}

/// Windows runs the recorder built by `cargo build --release` (no copy to make, unlike macOS's app bundle).
pub(crate) fn prepare_rec() -> bool {
    if cfg!(windows) {
        if Path::new("target/release/rec.exe").exists() {
            return true;
        }
        eprintln!("{RecNotBuilt}");
        return false;
    }
    unsupported("recording")
}

pub(crate) fn build_app(_app: &str) -> bool {
    unsupported("ozen app")
}
