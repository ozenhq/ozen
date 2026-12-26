//! The recorder's crate root (the `rec` target in Cargo.toml). On macOS the recorder is bin/rec/main.rs and on
//! Windows bin/rec/windows/main.rs, both loaded here as the module `app`. Elsewhere it says so, but its tests still build
//! the chunk writer and the cutter.
#[cfg(target_os = "macos")]
#[path = "../bin/rec/main.rs"]
mod app;

#[cfg(windows)]
#[path = "../bin/rec/windows/main.rs"]
mod app;

#[cfg(all(test, not(any(target_os = "macos", windows))))]
#[allow(dead_code)] // only the chunk writer's tests use these here
#[path = "../bin/rec/cut.rs"]
mod cut;

#[cfg(all(test, not(any(target_os = "macos", windows))))]
#[allow(dead_code)]
#[path = "../bin/rec/chunks.rs"]
mod chunks;

#[cfg(not(any(target_os = "macos", windows)))]
#[path = "../error.rs"]
#[allow(dead_code)] // this stub uses only `Unsupported`
mod error;

#[cfg(any(target_os = "macos", windows))]
fn main() {
    app::main()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn main() {
    eprintln!("{}", error::Unsupported("the recorder"));
    std::process::exit(1);
}
