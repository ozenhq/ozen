//! The app-bundle tools (Ozen.app, codesign, the recorder's stable copy) need macOS. Off macOS each one says
//! so and fails, so the commands that use them stop with a clear error.
fn unsupported() -> bool {
    eprintln!("not supported on this system yet");
    false
}

pub(crate) fn prepare(_built: &str, _bin: &str) -> bool {
    unsupported()
}

pub(crate) fn drop_script_envs() {}

pub(crate) fn prepare_rec() -> bool {
    unsupported()
}

pub(crate) fn build_app(_app: &str) -> bool {
    unsupported()
}
