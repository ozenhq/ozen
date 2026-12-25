//! "Who said this?": the menu for tagging a transcript line (`ozen tag-menu`, src/panel.rs, decides the entries),
//! and Play, to hear a line ozen isn't sure about before saying who it was.
use crate::{APP, App, cli, fail};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSEvent, NSMenu, NSMenuItem};
use objc2_foundation::{NSString, ns_string};

/// The menu for line `id`; its items call back into `app` (playLine:, newPerson:, ignoreAll:, pick:).
pub fn build(app: &App, id: &str) -> Retained<NSMenu> {
    let mtm = app.mtm();
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Who said this?"));
    for e in cli::json(&["tag-menu", id])
        .as_array()
        .into_iter()
        .flatten()
    {
        let title = e["title"].as_str().unwrap_or("");
        let (action, object) = match e["action"].as_str() {
            Some("separator") => {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            }
            Some("play") => (sel!(playLine:), serde_json::json!(id)),
            Some("new") => (sel!(newPerson:), serde_json::json!(id)),
            Some("ignore") => (
                sel!(ignoreAll:),
                if e["arg"].is_array() {
                    e["arg"].clone()
                } else {
                    serde_json::json!([id])
                },
            ),
            _ => (
                sel!(pick:),
                serde_json::json!([id, e["arg"].as_str().unwrap_or("")]),
            ),
        };
        // SAFETY: the target is the app delegate, alive for the process.
        let mi = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                ns_string!(""),
            )
        };
        unsafe {
            mi.setTarget(Some(app));
            mi.setRepresentedObject(Some(&NSString::from_str(&object.to_string())));
        }
        menu.addItem(&mi);
    }
    menu
}

/// Plays line `id` (`ozen play` starts it in the background), then brings the same menu back where it was clicked,
/// so you tag while it plays; Play again replays it.
pub fn play(id: String) {
    let at = NSEvent::mouseLocation(); // screen coordinates, where Play was clicked
    cli::run(&["play", &id.clone()], move |_, err, code| {
        if code != 0 {
            fail("Couldn't play this line", &err);
            return;
        }
        APP.with(|a| {
            let menu = build(a.get().unwrap(), &id);
            menu.popUpMenuPositioningItem_atLocation_inView(
                menu.itemAtIndex(0).as_deref(),
                at,
                None,
            );
        });
    });
}
