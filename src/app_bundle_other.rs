//! The app-bundle tools (Ozen.app, codesign, the recorder's stable copy) need macOS. Off macOS each one says
//! so and fails, so the commands that use them stop with a clear error.
use crate::error::Unsupported;

fn unsupported(what: &str) -> bool {
    eprintln!("{}", Unsupported(what));
    false
}

pub(crate) fn prepare(_built: &str, _bin: &str) -> bool {
    unsupported("the location helper")
}

pub(crate) fn drop_script_envs() {}

pub(crate) fn prepare_rec() -> bool {
    unsupported("recording")
}

pub(crate) fn build_app(_app: &str) -> bool {
    unsupported("ozen app")
}
