//! The review queue in a real browser: unsure lines are orange, Review N counts the ones still waiting, the keyboard
//! opens the most uncertain one and Escape returns focus to it, a tag lowers the count, and a phone width fits.
use crate::browser::{browser, eval, screenshot, set_width, wait_for};
use crate::support::{App, folder};
use headless_chrome::Tab;
use serde_json::{Value, json};
use std::fs;

const LINES: usize = 400;

/// 400 lines, all recent but line 0. Lines 10, 20, 30 and 40 are unsure (doubts 0.05, 0.02, 0.07, 0.03). Line 0 is
/// the most uncertain of all (0.01), but its ten minutes ran out: it is shown as unsure, and not counted.
fn fixture() -> tempfile::TempDir {
    let now = chrono::Utc::now().timestamp() as f64;
    let doubt = |i: usize| match i {
        0 => 0.01,
        10 => 0.05,
        20 => 0.02,
        30 => 0.07,
        40 => 0.03,
        _ => 0.5,
    };
    let at = |i: usize| {
        if i == 0 {
            now - 3600.0
        } else {
            now - (LINES - i) as f64
        }
    };
    let rows: String = (0..LINES)
        .map(|i| {
            json!({"id": format!("l{i:03}"), "t": at(i), "spk": "a", "src": "room", "text": format!("line {i}"), "doubt": doubt(i)})
                .to_string()
                + "\n"
        })
        .collect();
    folder(&[("lines.jsonl", rows)])
}

/// The ids of the lines whose speaker button is orange.
fn orange(tab: &Tab) -> Value {
    let ids = eval(
        tab,
        "JSON.stringify([...document.querySelectorAll('#lines .speaker.unsure')].map(b => b.closest('li').dataset.id))",
    );
    serde_json::from_str(ids.as_str().expect("a string")).expect("JSON")
}

#[test]
fn the_review_queue_counts_and_opens_the_most_uncertain_line() {
    let dir = fixture();
    let app = App::start(dir.path());

    // The state lists the lines still waiting, most uncertain first; the expired line 0 is left out.
    assert_eq!(
        app.state()["review"],
        json!(["l020", "l040", "l010", "l030"])
    );

    let browser = browser();
    let tab = browser.new_tab().expect("a tab");
    tab.navigate_to(&app.url)
        .expect("navigate")
        .wait_until_navigated()
        .expect("load");
    wait_for(
        &tab,
        "400 transcript lines",
        &format!("document.querySelectorAll('#lines li.line').length === {LINES}"),
    );
    wait_for(
        &tab,
        "the review count",
        "document.getElementById('review').textContent === 'Review 4'",
    );
    assert_eq!(
        eval(&tab, "document.getElementById('review').disabled"),
        false
    );

    // Every request the page made on load was answered with 200.
    let codes = eval(
        &tab,
        "JSON.stringify(performance.getEntriesByType('resource').filter(e => e.name.includes('/api/')).map(e => e.responseStatus))",
    );
    let codes: Vec<Value> = serde_json::from_str(codes.as_str().expect("a string")).expect("JSON");
    assert!(!codes.is_empty(), "the page made no API request");
    assert!(codes.iter().all(|c| *c == 200), "failed request: {codes:?}");

    // Orange only on the unsure lines; each speaker button still ends with its action.
    assert_eq!(
        orange(&tab),
        json!(["l000", "l010", "l020", "l030", "l040"])
    );
    assert_eq!(
        eval(
            &tab,
            "[...document.querySelectorAll('#lines .speaker')].every(b => b.getAttribute('aria-label').endsWith('change who said this line'))"
        ),
        true
    );
    assert_eq!(
        eval(
            &tab,
            "document.querySelector('#lines li[data-id=\"l020\"] .speaker').getAttribute('aria-label').includes('unsure')"
        ),
        true
    );
    assert_eq!(
        eval(
            &tab,
            "getComputedStyle(document.querySelector('#lines li[data-id=\"l020\"] .speaker')).borderColor !== getComputedStyle(document.querySelector('#lines li[data-id=\"l001\"] .speaker')).borderColor"
        ),
        true
    );
    screenshot(&tab, "review-desktop.png");

    // Keyboard: Review takes the focus; Enter opens the dialog for the most uncertain line, scrolled clear of #top.
    eval(&tab, "document.getElementById('review').focus()");
    assert_eq!(eval(&tab, "document.activeElement.id"), "review");
    tab.press_key("Enter").expect("enter");
    wait_for(
        &tab,
        "the menu",
        "document.querySelectorAll('#tag-menu button').length > 0",
    );
    assert_eq!(eval(&tab, "document.getElementById('tag').open"), true);
    assert_eq!(
        eval(&tab, "document.getElementById('tag-line').textContent"),
        "line 20"
    );
    assert_eq!(
        eval(
            &tab,
            "document.querySelector('#lines li[data-id=\"l020\"]').getBoundingClientRect().top >= document.getElementById('top').getBoundingClientRect().bottom"
        ),
        true
    );

    // Escape closes the dialog and returns the focus to that line's speaker button.
    tab.press_key("Escape").expect("escape");
    wait_for(
        &tab,
        "the dialog closed by Escape",
        "!document.getElementById('tag').open",
    );
    wait_for(
        &tab,
        "focus back on line 20",
        "document.activeElement.classList.contains('speaker') && document.activeElement.closest('li').dataset.id === 'l020'",
    );
    screenshot(&tab, "review-unsure-line.png");

    // Tagging the line with a new name takes it out of the queue: the count goes down.
    eval(&tab, "document.getElementById('review').focus()");
    tab.press_key("Enter").expect("enter");
    wait_for(
        &tab,
        "the menu again",
        "document.querySelectorAll('#tag-menu button').length > 0",
    );
    eval(
        &tab,
        "[...document.querySelectorAll('#tag-menu button')].find(b => b.textContent.startsWith('New person')).click()",
    );
    wait_for(
        &tab,
        "the name field",
        "!document.getElementById('tag-new').hidden && document.activeElement.id === 'tag-name'",
    );
    tab.type_str("Dana").expect("type");
    tab.press_key("Enter").expect("submit");
    wait_for(
        &tab,
        "the dialog closed by the tag",
        "!document.getElementById('tag').open",
    );
    wait_for(
        &tab,
        "the count down to 3",
        "document.getElementById('review').textContent === 'Review 3'",
    );
    wait_for(
        &tab,
        "focus on Review for the next line",
        "document.activeElement.id === 'review'",
    );
    assert_eq!(app.state()["review"], json!(["l040", "l010", "l030"]));
    let tags: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join("tags.json")).expect("tags.json"))
            .expect("JSON");
    assert_eq!(tags["l020"]["val"], "Dana", "saved on disk");
    assert_eq!(orange(&tab), json!(["l000", "l010", "l030", "l040"]));

    // Phone width: no horizontal scroll, and Review is on screen.
    set_width(&tab, 360);
    wait_for(
        &tab,
        "no horizontal scroll",
        "document.documentElement.scrollWidth <= document.documentElement.clientWidth",
    );
    assert_eq!(
        eval(
            &tab,
            "(() => { const r = document.getElementById('review').getBoundingClientRect(); return r.width > 0 && r.left >= 0 && r.right <= window.innerWidth; })()"
        ),
        true
    );
    screenshot(&tab, "review-phone-360.png");
    eval(
        &tab,
        "document.querySelector('#lines li[data-id=\"l040\"]').scrollIntoView()",
    );
    screenshot(&tab, "review-unsure-360.png");

    // Nothing left to ask about: Review is disabled, at both widths.
    fs::write(dir.path().join("lines.jsonl"), "").expect("no lines");
    wait_for(
        &tab,
        "Review disabled",
        "document.getElementById('review').disabled && document.getElementById('review').textContent === 'Review'",
    );
    screenshot(&tab, "review-none-360.png");
    set_width(&tab, 1000);
    screenshot(&tab, "review-none-desktop.png");
}
