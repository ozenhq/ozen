//! The Model menu of Advanced settings: which speech-to-text model the transcriber uses (`ozen model`).
use crate::cli;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSPopUpButton, NSStackView, NSTextField, NSView};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, ns_string};
use serde_json::Value;

pub(super) const NOTE: &str = concat!(
    "Whisper writes punctuation. Fast hears Hebrew and English together and uses much less of your Mac, but writes ",
    "no punctuation or capital letters. My voice is Fast trained on your recordings. A change takes effect in a few ",
    "seconds, mid-recording too. The first use of a model downloads it (2 to 3 GB). A speech server you set ",
    "receives the audio of each clip."
);

/// The label and the menu. Picking an item sends `action` to `target`.
pub(super) fn row(mtm: MainThreadMarker, target: &AnyObject, action: Sel) -> Retained<NSStackView> {
    let popup = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 25.0)),
        false,
    );
    popup.setAutoenablesItems(false); // ours say which model can be chosen
    let models = cli::json(&["models"]);
    for m in models.as_array().into_iter().flatten() {
        let available = m["available"] == Value::Bool(true);
        popup.addItemWithTitle(&NSString::from_str(&title(m)));
        if let Some(item) = popup.lastItem() {
            item.setEnabled(available);
            if m["on"] == Value::Bool(true) {
                popup.selectItem(Some(&item));
            }
        }
    }
    // SAFETY: the target is the app object, which outlives the window; the action takes the sender.
    unsafe {
        popup.setTarget(Some(target));
        popup.setAction(Some(action));
    }
    let label = NSTextField::labelWithString(ns_string!("Model"), mtm);
    let row =
        NSStackView::stackViewWithViews(&NSArray::from_slice(&[&*label as &NSView, &popup]), mtm);
    row.setSpacing(12.0);
    row
}

fn title(m: &Value) -> String {
    let title = m["title"].as_str().unwrap_or_default();
    if m["available"] == Value::Bool(true) {
        title.to_string()
    } else {
        format!("{title}: not trained yet")
    }
}

/// Save the picked item: the menu lists the models in `ozen models` order.
pub(super) fn picked(popup: &NSPopUpButton) {
    let models = cli::json(&["models"]);
    let id = usize::try_from(popup.indexOfSelectedItem())
        .ok()
        .and_then(|i| models[i]["id"].as_str().map(String::from));
    if let Some(id) = id {
        cli::run(&["model", &id], |_, err, code| {
            if code != 0 {
                eprintln!("ozen model: {err}");
            }
        });
    }
}
