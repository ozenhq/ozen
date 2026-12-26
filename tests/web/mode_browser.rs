//! The record mode in a real browser: the page shows the saved mode, the arrow keys switch it and the file follows,
//! the control fits a phone width, and no API request fails. The Always steps are not run on Windows: Always starts
//! a recording at once there.
use crate::browser::{browser, eval, screenshot, set_width, wait_for};
use crate::support::{App, folder};
use headless_chrome::{Browser, Tab};
use serde_json::Value;
#[cfg(not(windows))] // Only the Off-Windows test reads the saved file
use std::fs;
use std::sync::Arc;

/// Opens the panel and waits until the saved mode is shown.
fn load(browser: &Browser, url: &str) -> Arc<Tab> {
    let tab = browser.new_tab().expect("a tab");
    tab.navigate_to(url)
        .expect("navigate")
        .wait_until_navigated()
        .expect("load");
    wait_for(
        &tab,
        "the record mode",
        "!!document.querySelector('input[name=mode]:checked')",
    );
    tab
}

#[test]
fn the_record_mode_fits_a_phone_and_no_request_fails() {
    let dir = folder(&[]);
    let app = App::start(dir.path()); // Meetings: nothing starts here
    let browser = browser();
    let tab = load(&browser, &app.url);
    assert_eq!(
        eval(
            &tab,
            "document.querySelector('input[name=mode]:checked').value"
        ),
        "meetings"
    );
    set_width(&tab, 360);
    wait_for(
        &tab,
        "no horizontal scroll",
        "document.documentElement.scrollWidth <= document.documentElement.clientWidth",
    );
    assert_eq!(
        eval(
            &tab,
            "[...document.querySelectorAll('#mode-set label')].every(l => l.getBoundingClientRect().height >= 44)"
        ),
        true
    );
    screenshot(&tab, "mode-phone-360.png");
    let codes = eval(
        &tab,
        "JSON.stringify(performance.getEntriesByType('resource').filter(e => e.name.includes('/api/')).map(e => e.responseStatus))",
    );
    let codes: Vec<Value> = serde_json::from_str(codes.as_str().expect("a string")).expect("JSON");
    assert!(codes.iter().all(|c| *c == 200), "failed request: {codes:?}");
}

#[test]
#[cfg(not(windows))] // Always starts a recording at once: a Windows runner would record
fn the_arrow_keys_switch_the_mode_and_the_file_follows() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let browser = browser();
    let tab = load(&browser, &app.url);
    eval(&tab, "document.getElementById('mode-meetings').focus()");
    tab.press_key("ArrowLeft").expect("arrow");
    wait_for(
        &tab,
        "Always checked, focus kept",
        "document.getElementById('mode-always').checked && document.activeElement.id === 'mode-always' && !document.getElementById('mode-always').disabled",
    );
    let saved = fs::read_to_string(dir.path().join("record-mode")).expect("the saved mode");
    assert_eq!(saved, "always");
    // Always starts at once. Off Windows `ozen start` refuses, and the failure shows under Warnings.
    wait_for(
        &tab,
        "the automatic start failure under Warnings",
        "[...document.querySelectorAll('#warning-list li')].some(li => li.textContent.includes('Automatic start failed'))",
    );
    screenshot(&tab, "mode-always-error.png");
    tab.press_key("ArrowRight").expect("arrow");
    wait_for(
        &tab,
        "Meetings checked, focus kept",
        "document.getElementById('mode-meetings').checked && document.activeElement.id === 'mode-meetings' && !document.getElementById('mode-meetings').disabled",
    );
    let saved = fs::read_to_string(dir.path().join("record-mode")).expect("the saved mode");
    assert_eq!(saved, "meetings");
    let codes = eval(
        &tab,
        "JSON.stringify(performance.getEntriesByType('resource').filter(e => e.name.includes('/api/')).map(e => e.responseStatus))",
    );
    let codes: Vec<Value> = serde_json::from_str(codes.as_str().expect("a string")).expect("JSON");
    assert!(codes.iter().all(|c| *c == 200), "failed request: {codes:?}");
}
