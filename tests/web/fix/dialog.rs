//! Fixing a line's text in a real browser: the keyboard opens the dialog, Enter saves, focus returns to the line's
//! text, the dialog fits a phone width, Escape closes it, and a corrupt fixes.json shows its error in the dialog.
use super::voiced;
use crate::browser::{browser, eval, screenshot, set_width, wait_for};
use crate::support::{App, folder};
use headless_chrome::Tab;
use serde_json::Value;
use std::fs;

/// Focuses line `id`'s text button, as Tab would, and presses Enter on it.
fn open_fix(tab: &Tab, id: &str) {
    eval(
        tab,
        &format!("document.querySelector('#lines li[data-id=\"{id}\"] .text').focus()"),
    );
    tab.press_key("Enter").expect("enter");
    wait_for(
        tab,
        "the fix dialog",
        "document.getElementById('fix').open && document.activeElement.id === 'fix-text'",
    );
}

/// Every /api/ request the page made was answered with 200.
fn api_codes_are_200(tab: &Tab) {
    let codes = eval(
        tab,
        "JSON.stringify(performance.getEntriesByType('resource').filter(e => e.name.includes('/api/')).map(e => e.responseStatus))",
    );
    let codes: Vec<Value> = serde_json::from_str(codes.as_str().expect("a string")).expect("JSON");
    assert!(codes.iter().all(|c| *c == 200), "failed request: {codes:?}");
}

fn load(app: &App, tab: &Tab) {
    tab.navigate_to(&app.url)
        .expect("navigate")
        .wait_until_navigated()
        .expect("load");
    wait_for(
        tab,
        "the transcript lines",
        "document.querySelectorAll('#lines li.line').length === 2",
    );
}

#[test]
fn a_line_text_is_fixed_from_the_keyboard_and_focus_returns() {
    let dir = folder(&[("lines.jsonl", voiced(2))]);
    let app = App::start(dir.path());
    let browser = browser();
    let tab = browser.new_tab().expect("a tab");
    load(&app, &tab);
    assert_eq!(
        eval(
            &tab,
            "document.querySelector('#lines li[data-id=\"l000\"] .text').getAttribute('aria-label')"
        ),
        "hello there, fix this text"
    );
    api_codes_are_200(&tab);

    // Keyboard: Enter on the text opens the dialog with the text in the field, and the field has the focus.
    open_fix(&tab, "l000");
    assert_eq!(
        eval(&tab, "document.getElementById('fix-text').value"),
        "hello there"
    );
    screenshot(&tab, "fix-desktop.png");

    // Enter saves the new text: the dialog closes, the line shows it, and focus is back on the line's text.
    eval(&tab, "document.getElementById('fix-text').value = ''");
    tab.type_str("Hi Dana").expect("type");
    tab.press_key("Enter").expect("save");
    wait_for(
        &tab,
        "the dialog closed",
        "!document.getElementById('fix').open",
    );
    wait_for(
        &tab,
        "the new text",
        "document.querySelector('#lines li[data-id=\"l000\"] .text').textContent === 'Hi Dana'",
    );
    let saved = fs::read_to_string(dir.path().join("fixes.json")).expect("fixes.json");
    assert!(saved.contains("Hi Dana"), "saved on disk: {saved}");
    wait_for(
        &tab,
        "focus back on the line",
        "document.activeElement.classList.contains('text') && document.activeElement.closest('li').dataset.id === 'l000'",
    );

    // Phone width: the dialog fits 360px and does not scroll sideways; Escape closes it and focus returns.
    open_fix(&tab, "l000");
    set_width(&tab, 360);
    wait_for(
        &tab,
        "no horizontal scroll",
        "document.documentElement.scrollWidth <= document.documentElement.clientWidth",
    );
    assert_eq!(
        eval(
            &tab,
            "document.getElementById('fix').getBoundingClientRect().right <= window.innerWidth"
        ),
        true
    );
    screenshot(&tab, "fix-phone-360.png");
    tab.press_key("Escape").expect("escape");
    wait_for(
        &tab,
        "the dialog closed by Escape",
        "!document.getElementById('fix').open",
    );
    wait_for(
        &tab,
        "focus back after Escape",
        "document.activeElement.classList.contains('text') && document.activeElement.closest('li').dataset.id === 'l000'",
    );
    api_codes_are_200(&tab);
}

#[test]
fn a_corrupt_fixes_json_shows_the_error_inside_the_dialog() {
    let dir = folder(&[("lines.jsonl", voiced(2))]);
    let app = App::start(dir.path());
    let browser = browser();
    let tab = browser.new_tab().expect("a tab");
    load(&app, &tab);
    // checked before the error is provoked: the page loaded without a failed request
    api_codes_are_200(&tab);

    fs::write(dir.path().join("fixes.json"), "not json").expect("a corrupt fixes.json");
    open_fix(&tab, "l000");
    tab.press_key("Enter").expect("save");
    wait_for(
        &tab,
        "the error in the dialog",
        "document.getElementById('fix-state').classList.contains('err') && document.getElementById('fix').open",
    );
    assert_eq!(
        eval(
            &tab,
            "document.getElementById('fix-state').textContent.startsWith('Ozen could not read fixes.json')"
        ),
        true
    );
    assert_eq!(
        eval(&tab, "document.getElementById('fix-face').hidden"),
        false
    );
    set_width(&tab, 360);
    screenshot(&tab, "fix-error-360.png");
    assert_eq!(
        fs::read_to_string(dir.path().join("fixes.json")).expect("fixes.json"),
        "not json"
    );
}
