//! The location helper's crate root (the `locate` target in Cargo.toml). On macOS it is bin/locate.rs, loaded
//! here as the module `app`.
#[cfg(target_os = "macos")]
#[path = "../bin/locate.rs"]
mod app;

#[cfg(target_os = "macos")]
fn main() {
    app::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("the location helper is not supported on this system yet");
    std::process::exit(1);
}
