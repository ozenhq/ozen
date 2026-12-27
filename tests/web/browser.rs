//! The panel in a real browser: the page, the keyboard, phone width, a model pick, Start, and the error text.
use crate::support::{App, chosen, fixture, folder};
use headless_chrome::protocol::cdp::Emulation::SetDeviceMetricsOverride;
use headless_chrome::protocol::cdp::Page::CaptureScreenshotFormatOption;
use headless_chrome::{Browser, LaunchOptions, Tab};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// Chrome or Edge. Fails, does not skip, when neither is found.
pub fn browser() -> Browser {
    let edge = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.exists());
    let path = std::env::var_os("OZEN_CHROME").map(PathBuf::from).or(edge);
    let options = LaunchOptions::default_builder()
        .headless(true)
        .sandbox(false)
        .window_size(Some((1000, 800)))
        .path(path)
        .build()
        .expect("browser options");
    Browser::new(options)
        .expect("no Chrome or Edge found: install one, or set OZEN_CHROME to its path")
}

pub fn eval(tab: &Tab, expr: &str) -> Value {
    tab.evaluate(expr, false)
        .expect("evaluate")
        .value
        .unwrap_or(Value::Null)
}

/// Polls a JavaScript condition for up to 20 seconds.
pub fn wait_for(tab: &Tab, what: &str, expr: &str) {
    let until = Instant::now() + Duration::from_secs(20);
    while eval(tab, expr) != Value::Bool(true) {
        assert!(Instant::now() < until, "timed out waiting for: {what}");
        thread::sleep(Duration::from_millis(200));
    }
}

pub fn screenshot(tab: &Tab, name: &str) {
    if let Some(dir) = std::env::var_os("OZEN_SCREENSHOTS") {
        let png = tab
            .capture_screenshot(CaptureScreenshotFormatOption::Png, None, None, true)
            .expect("screenshot");
        fs::write(Path::new(&dir).join(name), png).expect("write screenshot");
    }
}

/// Emulates the viewport: a real window cannot be as narrow as a phone on Windows.
pub fn set_width(tab: &Tab, width: u32) {
    tab.call_method(SetDeviceMetricsOverride {
        width,
        height: 800,
        device_scale_factor: 1.0,
        mobile: false,
        scale: None,
        screen_width: None,
        screen_height: None,
        position_x: None,
        position_y: None,
        dont_set_visible_size: None,
        screen_orientation: None,
        viewport: None,
        display_feature: None,
        device_posture: None,
    })
    .expect("resize");
    wait_for(
        tab,
        "the new width",
        &format!("window.innerWidth === {width}"),
    );
}

#[test]
fn panel_in_a_browser() {
    let dir = fixture();
    let mut app = App::start(dir.path());
    let browser = browser();
    let tab = browser.new_tab().expect("a tab");
    tab.navigate_to(&app.url)
        .expect("navigate")
        .wait_until_navigated()
        .expect("load");
    wait_for(
        &tab,
        "400 transcript lines",
        "document.querySelectorAll('#lines li.line').length === 400",
    );
    wait_for(
        &tab,
        "the status",
        "document.getElementById('status').textContent === 'Stopped'",
    );

    // Every request the page made was answered with 200.
    let codes = eval(
        &tab,
        "JSON.stringify(performance.getEntriesByType('resource').filter(e => e.name.includes('/api/')).map(e => e.responseStatus))",
    );
    let codes: Vec<Value> = serde_json::from_str(codes.as_str().expect("a string")).expect("JSON");
    assert!(!codes.is_empty(), "the page made no API request");
    assert!(codes.iter().all(|c| *c == 200), "failed request: {codes:?}");

    // Hebrew lines are right to left; the others are not.
    assert_eq!(
        eval(
            &tab,
            "getComputedStyle(document.querySelector('#lines p[dir=\"rtl\"]')).direction"
        ),
        "rtl"
    );
    assert_eq!(
        eval(
            &tab,
            "getComputedStyle(document.querySelector('#lines p[dir=\"ltr\"]')).direction"
        ),
        "ltr"
    );

    // The page opens at the newest line.
    wait_for(
        &tab,
        "the newest line in view",
        "window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 40",
    );

    // Keyboard: Start comes first (Pause and Stop are off while stopped), then the model menu.
    tab.press_key("Tab").expect("tab");
    assert_eq!(eval(&tab, "document.activeElement.id"), "start");
    assert_eq!(
        eval(
            &tab,
            "getComputedStyle(document.activeElement).outlineStyle"
        ),
        "solid"
    );
    tab.press_key("Tab").expect("tab");
    assert_eq!(eval(&tab, "document.activeElement.id"), "mode-meetings");
    tab.press_key("Tab").expect("tab");
    assert_eq!(eval(&tab, "document.activeElement.id"), "model");

    // Desktop, then phone width: no horizontal scroll, Stop still on screen.
    screenshot(&tab, "desktop-1000.png");
    set_width(&tab, 360);
    wait_for(
        &tab,
        "the phone layout",
        "document.documentElement.scrollWidth <= document.documentElement.clientWidth",
    );
    assert_eq!(
        eval(
            &tab,
            "document.getElementById('stop').getBoundingClientRect().right <= window.innerWidth"
        ),
        true
    );
    screenshot(&tab, "phone-360.png");

    // Picking a model in the menu changes the CLI's choice.
    tab.evaluate(
        "(() => { document.getElementById('model').value = 'whisper'; document.getElementById('use-model').click(); })()",
        false,
    )
    .expect("pick");
    let until = Instant::now() + Duration::from_secs(20);
    while chosen(dir.path()) != "whisper" {
        assert!(
            Instant::now() < until,
            "the model pick did not reach ozen models"
        );
        thread::sleep(Duration::from_millis(200));
    }

    // Start on this system: the CLI's message shows and the state stays.
    // Windows records, so there it gets as far as looking for the recorder, which this folder lacks.
    let why = if cfg!(windows) {
        "the recorder is not built"
    } else {
        "macOS only"
    };
    tab.find_element("#start")
        .expect("start")
        .click()
        .expect("click");
    wait_for(
        &tab,
        "the CLI message",
        &format!("document.getElementById('message').textContent.includes('{why}')"),
    );
    assert_eq!(
        eval(&tab, "document.getElementById('status').textContent"),
        "Stopped"
    );

    // A line fixed after it was shown is redrawn in place.
    fs::write(
        dir.path().join("fixes.json"),
        r#"{"l499":"corrected words"}"#,
    )
    .expect("fix");
    wait_for(
        &tab,
        "the corrected text",
        "document.querySelector('#lines li[data-id=\"l499\"] p').textContent === 'corrected words'",
    );

    // The server goes away: the page says so.
    app.child.kill().expect("kill the server");
    wait_for(
        &tab,
        "the error text",
        "document.getElementById('error').hidden === false && document.getElementById('error').textContent.includes('Ozen is not answering')",
    );
}

#[test]
fn empty_transcript_says_press_start() {
    let dir = folder(&[]);
    let app = App::start(dir.path());
    let browser = browser();
    let tab = browser.new_tab().expect("a tab");
    tab.navigate_to(&app.url)
        .expect("navigate")
        .wait_until_navigated()
        .expect("load");
    wait_for(
        &tab,
        "the empty text",
        "document.getElementById('empty').hidden === false",
    );
    assert_eq!(
        eval(&tab, "document.getElementById('empty').textContent"),
        "No transcript yet. Press Start."
    );
}
