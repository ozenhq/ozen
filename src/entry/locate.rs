//! The location helper's crate root (the `locate` target in Cargo.toml). On macOS it is bin/locate.rs, loaded
//! here as the module `app`.
#[cfg(target_os = "macos")]
#[path = "../bin/locate.rs"]
mod app;

#[cfg(not(target_os = "macos"))]
#[path = "../error.rs"]
#[allow(dead_code)] // this stub uses only `Unsupported`
mod error;

#[cfg(target_os = "macos")]
fn main() {
    app::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("{}", error::Unsupported("the location helper"));
    std::process::exit(1);
}
