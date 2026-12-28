//! The tag dialog in a real browser: the keyboard opens it, Play loads the clip, a new name tags the line, focus
//! returns to the speaker, the dialog fits a phone width, Escape closes it, and no API request fails.
use crate::browser::{browser, eval, screenshot, set_width, wait_for};
use crate::support::{App, fixture};
use headless_chrome::Tab;
use serde_json::Value;
use std::fs;

/// Focuses the dialog's first button whose text starts with `start`, then presses Enter on it.
fn press(tab: &Tab, start: &str) {
    let expr = format!(
        "(() => {{ const b = [...document.querySelectorAll('#tag button')].find(b => b.textContent.startsWith({})); if (b) b.focus(); return !!b; }})()",
        serde_json::to_string(start).expect("a string")
    );
    assert_eq!(
        eval(tab, &expr),
        Value::Bool(true),
        "no dialog button: {start}"
    );
    tab.press_key("Enter").expect("enter");
}

/// Focuses line `id`'s speaker button, as Tab would, and presses Enter on it.
fn open_dialog(tab: &Tab, id: &str) {
    eval(
        tab,
        &format!("document.querySelector('#lines li[data-id=\"{id}\"] .speaker').focus()"),
    );
    tab.press_key("Enter").expect("enter");
    wait_for(
        tab,
        "the menu",
        "document.querySelectorAll('#tag-menu button').length > 0",
    );
}

#[test]
fn the_speaker_opens_a_dialog_that_tags_and_returns_focus() {
    let dir = fixture();
    fs::create_dir(dir.path().join("clips")).expect("clips folder");
    fs::write(dir.path().join("clips/l499.m4a"), "fake audio").expect("clip");
    let app = App::start(dir.path());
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
    assert_eq!(
        eval(
            &tab,
            "document.querySelector('#lines li[data-id=\"l499\"] .speaker').getAttribute('aria-label').endsWith('change who said this line')"
        ),
        true
    );

    // Keyboard: Enter on the speaker opens the dialog, and its first entry has the focus.
    open_dialog(&tab, "l499");
    assert_eq!(eval(&tab, "document.getElementById('tag').open"), true);
    assert_eq!(
        eval(&tab, "document.activeElement.parentElement.id"),
        "tag-menu"
    );
    screenshot(&tab, "dialog-desktop.png");

    // Play: the clip plays from a blob: URL.
    press(&tab, "▶ Play");
    wait_for(
        &tab,
        "the audio source",
        "document.getElementById('tag-audio').src.startsWith('blob:')",
    );
    assert_eq!(
        eval(&tab, "document.getElementById('tag-audio').hidden"),
        false
    );

    // New person: the name field gets the focus; the typed name tags the line and closes the dialog.
    press(&tab, "New person");
    wait_for(
        &tab,
        "the name field",
        "!document.getElementById('tag-new').hidden && document.activeElement.id === 'tag-name'",
    );
    tab.type_str("Dana").expect("type");
    tab.press_key("Enter").expect("submit");
    wait_for(
        &tab,
        "the dialog closed",
        "!document.getElementById('tag').open",
    );
    wait_for(
        &tab,
        "the new speaker",
        "document.querySelector('#lines li[data-id=\"l499\"] .speaker').textContent.startsWith('Dana')",
    );
    let tags = fs::read_to_string(dir.path().join("tags.json")).expect("tags.json");
    let tags: Value = serde_json::from_str(&tags).expect("JSON");
    assert_eq!(tags["l499"]["val"], "Dana", "saved on disk");
    wait_for(
        &tab,
        "focus back on the line",
        "document.activeElement.classList.contains('speaker') && document.activeElement.closest('li').dataset.id === 'l499'",
    );

    // Phone width: the dialog fits 360px and does not scroll sideways; Escape closes it and stops the clip.
    open_dialog(&tab, "l499");
    set_width(&tab, 360);
    wait_for(
        &tab,
        "no horizontal scroll",
        "document.documentElement.scrollWidth <= document.documentElement.clientWidth",
    );
    assert_eq!(
        eval(
            &tab,
            "document.getElementById('tag').getBoundingClientRect().right <= window.innerWidth"
        ),
        true
    );
    screenshot(&tab, "dialog-phone-360.png");
    tab.press_key("Escape").expect("escape");
    wait_for(
        &tab,
        "the dialog closed by Escape",
        "!document.getElementById('tag').open",
    );
    assert_eq!(
        eval(&tab, "document.getElementById('tag-audio').hidden"),
        true
    );
    wait_for(
        &tab,
        "focus back after Escape",
        "document.activeElement.classList.contains('speaker') && document.activeElement.closest('li').dataset.id === 'l499'",
    );

    // Every request the page made was answered with 200.
    let codes = eval(
        &tab,
        "JSON.stringify(performance.getEntriesByType('resource').filter(e => e.name.includes('/api/')).map(e => e.responseStatus))",
    );
    let codes: Vec<Value> = serde_json::from_str(codes.as_str().expect("a string")).expect("JSON");
    assert!(codes.iter().all(|c| *c == 200), "failed request: {codes:?}");
}

/// Makes the page's next POST to `path` get `body` as plain text with `status`, from a fetch stub, not from the server.
fn answer_next_post(tab: &Tab, path: &str, status: u16, body: &str) {
    let expr = format!(
        "(() => {{
            if (!window.__real) {{
                window.__real = window.fetch.bind(window);
                window.__answers = {{}};
                window.fetch = (url, opt) => {{
                    const a = window.__answers[String(url)];
                    if (!a || opt?.method !== 'POST') return window.__real(url, opt);
                    delete window.__answers[String(url)];
                    return Promise.resolve(new Response(a[1], {{ status: a[0], headers: {{ 'Content-Type': 'text/plain' }} }}));
                }};
            }}
            window.__answers[{path}] = [{status}, {body}];
        }})()",
        path = serde_json::to_string(path).expect("a string"),
        body = serde_json::to_string(body).expect("a string"),
    );
    eval(tab, &expr);
}

/// Clicks a record mode that is not checked: the page sends the change.
fn click_other_mode(tab: &Tab) {
    wait_for(
        tab,
        "the mode choice to be enabled",
        "!document.getElementById('mode-set').disabled",
    );
    eval(
        tab,
        "[...document.querySelectorAll('input[name=mode]')].find(r => !r.checked).click()",
    );
}

#[test]
fn an_unreadable_2xx_reply_is_not_shown_as_server_text() {
    let dir = fixture();
    let app = App::start(dir.path());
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
    let unread = "Ozen sent an answer that this page cannot read.";

    // A command answers 200 with text that is not JSON: the page's sentence, without "Not done:".
    answer_next_post(&tab, "/api/mode", 200, "not json");
    click_other_mode(&tab);
    wait_for(
        &tab,
        "the page's sentence for an unreadable reply",
        &format!("document.getElementById('message').textContent.startsWith('{unread}')"),
    );
    assert_eq!(
        eval(
            &tab,
            "document.getElementById('message').textContent.includes('Not done')"
        ),
        false
    );

    // A command answers 200 with JSON that is not {ok, message}: the same sentence, not "Ozen is not answering".
    answer_next_post(&tab, "/api/mode", 200, "null");
    eval(&tab, "document.getElementById('message').textContent = ''");
    click_other_mode(&tab);
    wait_for(
        &tab,
        "the page's sentence for a null reply",
        &format!("document.getElementById('message').textContent.startsWith('{unread}')"),
    );

    // A command refused with plain text: the server's text, with "Not done:".
    answer_next_post(&tab, "/api/mode", 409, "Ozen is busy.");
    click_other_mode(&tab);
    wait_for(
        &tab,
        "the server's text for a refused reply",
        "document.getElementById('message').textContent.startsWith('Not done: Ozen is busy.')",
    );

    // A tag save answers 200 with text that is not JSON: the dialog stays open with the page's sentence.
    open_dialog(&tab, "l499");
    press(&tab, "New person");
    wait_for(
        &tab,
        "the name field",
        "!document.getElementById('tag-new').hidden && document.activeElement.id === 'tag-name'",
    );
    answer_next_post(&tab, "/api/tag", 200, "not json");
    tab.type_str("Dana").expect("type");
    tab.press_key("Enter").expect("submit");
    wait_for(
        &tab,
        "the page's sentence in the dialog",
        &format!(
            "document.getElementById('tag-state').textContent.startsWith('{unread} Your change may be saved')"
        ),
    );
    assert_eq!(eval(&tab, "document.getElementById('tag').open"), true);

    // A tag save refused with plain text: the server's text stays in the dialog.
    answer_next_post(&tab, "/api/tag", 409, "Ozen is busy.");
    eval(&tab, "document.getElementById('tag-new').requestSubmit()");
    wait_for(
        &tab,
        "the server's text in the dialog",
        "document.getElementById('tag-state').textContent === 'Ozen is busy.'",
    );

    // The same, with the dialog closed before the reply: the sentence goes to the page, marked as a failure.
    answer_next_post(&tab, "/api/tag", 200, "not json");
    eval(
        &tab,
        "document.getElementById('tag-new').requestSubmit(); document.getElementById('tag').close()",
    );
    wait_for(
        &tab,
        "the page's sentence after the dialog closed",
        &format!(
            "(m => m.startsWith('{unread} Your change may be saved') && m.endsWith('(◕‿◕)'))(document.getElementById('message').textContent)"
        ),
    );
}
