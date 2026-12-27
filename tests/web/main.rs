//! `ozen app` off macOS, end to end: the panel server's checks on the built binary, the CLI it drives, and the page
//! in a real browser (Chrome or Edge, found by headless_chrome; OZEN_CHROME sets the path). The server runs on a temp
//! folder (OZEN_DIR) with OZEN_NO_BROWSER=1, so no browser or tray opens. OZEN_SCREENSHOTS=<dir> saves screenshots.
#![cfg(not(target_os = "macos"))]
mod browser;
mod data_files;
mod errors;
mod fix;
mod http;
mod mode_browser;
mod review;
mod support;
mod tag;
mod tag_browser;
