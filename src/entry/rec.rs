//! The recorder's crate root (the `rec` target in Cargo.toml). On macOS the recorder is bin/rec/main.rs, loaded
//! here as the module `app`.
#[cfg(target_os = "macos")]
#[path = "../bin/rec/main.rs"]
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
    eprintln!("{}", error::Unsupported("the recorder"));
    std::process::exit(1);
}
