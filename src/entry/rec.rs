//! The recorder's crate root (the `rec` target in Cargo.toml). On macOS the recorder is bin/rec/main.rs, loaded
//! here as the module `app`.
#[cfg(target_os = "macos")]
#[path = "../bin/rec/main.rs"]
mod app;

#[cfg(target_os = "macos")]
fn main() {
    app::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("the recorder is not supported on this system yet");
    std::process::exit(1);
}
