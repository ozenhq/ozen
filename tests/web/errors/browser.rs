//! The page's error texts in a real browser: a network failure, a refused request with no reason and with one, an
//! answer that is not JSON, and a page that cannot show the answer. Each shows its own text; the next poll that works
//! clears it. The served page has no script marker left, and "Ozen is not answering" is written once.
use crate::browser::{browser, eval, wait_for};
use crate::support::{App, fixture, send};
use headless_chrome::Tab;

/// Makes the page's /api/state calls use `reply`, a JavaScript function that returns a Promise of a Response.
/// Other calls, and the first real fetch, go through window.__real.
fn fake_state(tab: &Tab, reply: &str) {
    eval(
        tab,
        &format!(
            "(() => {{ window.__real ??= window.fetch; const real = window.__real; const reply = {reply}; \
             window.fetch = (u, o) => String(u).startsWith('/api/state') ? reply(u, o) : real(u, o); return true; }})()"
        ),
    );
}

fn restore_fetch(tab: &Tab) {
    eval(tab, "window.fetch = window.__real; true");
}

/// Waits until the error box shows `text` under the status `status`, with every control off and Retry on.
fn shows(tab: &Tab, what: &str, text: &str, status: &str) {
    let text = serde_json::to_string(text).expect("a string");
    let status = serde_json::to_string(status).expect("a string");
    wait_for(
        tab,
        what,
        &format!(
            "document.getElementById('error').hidden === false && \
             document.getElementById('error-text').textContent.includes({text}) && \
             document.getElementById('status').textContent === {status} && \
             document.getElementById('start').disabled && !document.getElementById('retry').disabled"
        ),
    );
}

#[test]
fn each_failure_shows_its_own_text_and_the_next_poll_clears_it() {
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
        "the status",
        "document.getElementById('status').textContent === 'Stopped'",
    );

    // (what, the fake reply, the text the box shows, the status word)
    let cases = [
        (
            "a network failure",
            "() => Promise.reject(new TypeError('offline'))",
            "Ozen is not answering.",
            "No connection",
        ),
        (
            "a refused request with no reason",
            "() => Promise.resolve(new Response('', { status: 500 }))",
            "Ozen refused the request and gave no reason",
            "Request refused",
        ),
        (
            "a refused request with a reason",
            "() => Promise.resolve(new Response('The speech server is down', { status: 503 }))",
            "The speech server is down.",
            "Request refused",
        ),
        (
            "an answer that is not JSON",
            "() => Promise.resolve(new Response('not json', { status: 200 }))",
            "Ozen sent an answer that this page cannot read.",
            "Page error",
        ),
        (
            "a page that cannot show the answer",
            "async (u, o) => { const s = await (await window.__real(u, o)).json(); s.health = null; \
             return new Response(JSON.stringify(s), { status: 200 }); }",
            "The page failed to show the answer.",
            "Page error",
        ),
    ];
    for (what, reply, text, status) in cases {
        fake_state(&tab, reply);
        shows(&tab, what, text, status);
        restore_fetch(&tab);
        wait_for(
            &tab,
            &format!("the next poll after {what}"),
            "document.getElementById('error').hidden === true && document.getElementById('status').textContent === 'Stopped'",
        );
    }
}

#[test]
fn the_page_has_no_marker_left_and_says_not_answering_once() {
    let dir = fixture();
    let app = App::start(dir.path());
    let r = send(app.port, "GET", "/", &[], "");
    assert!(
        !r.body.contains("/*ERRORS_JS*/") && !r.body.contains("/*NO_REASON*/"),
        "the script markers are replaced"
    );
    assert_eq!(
        r.body.matches("Ozen is not answering").count(),
        1,
        "the text is written once"
    );
}
