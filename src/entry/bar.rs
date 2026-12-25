//! The menu bar app's crate root (the `bar` target in Cargo.toml). On macOS the app is bin/bar/main.rs, loaded
//! here as the module `app`; its files name the app's items as `crate::X`, so those are re-exported at this root.
#[cfg(target_os = "macos")]
#[path = "../bin/bar/main.rs"]
mod app;

#[cfg(all(test, target_os = "macos"))]
pub(crate) use app::meetings_tab;
#[cfg(target_os = "macos")]
pub(crate) use app::{
    APP, App, ask, cli, confirm, crdt, fail, later, main_thread, places, timeline,
};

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
    eprintln!("{}", error::Unsupported("the menu bar app"));
    std::process::exit(1);
}
