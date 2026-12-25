use super::*;

fn obj(v: Value) -> Row {
    v.as_object().unwrap().clone()
}

fn row(id: &str, t: f64, spk: &str, extra: Value) -> Row {
    let mut r = obj(json!({"id": id, "t": t, "spk": spk, "text": "hi"}));
    r.extend(obj(extra));
    r
}

fn titles(menu: &[Value]) -> Vec<&str> {
    menu.iter().map(|m| m["title"].as_str().unwrap()).collect()
}

#[test]
fn tag_menu_offers_people_new_and_each_ignored_voice() {
    let rows = [
        row("a", 1.0, "S2", json!({"run": 7})),
        row("b", 2.0, "S2", json!({"run": 7})),
        row("c", 3.0, "S2", json!({"run": 6})), // S2 of another run: a different voice
        row("d", 4.0, "S1", json!({"run": 7})),
        row("e", 5.0, "S2", json!({"run": 7})),
    ];
    let tags = obj(json!({"d": "Dana", "x": "Ignored", "y": "Ignored 2"}));
    let menu = tag_menu(
        "a",
        &rows,
        &tags,
        &Row::new(),
        &["Avi".into(), "Dana".into()],
        false,
    );
    insta::assert_json_snapshot!(menu);
    let named = tag_menu("d", &rows, &tags, &Row::new(), &[], false);
    assert!(
        !titles(&named).iter().any(|t| t.starts_with("Ignore all")),
        "a named person is never one click from ignored"
    );
}

#[test]
fn tag_menu_plays_the_line_first_when_its_audio_is_kept() {
    let rows = [row("a", 1.0, "S1", json!({"d": 3.6}))];
    let menu = tag_menu("a", &rows, &Row::new(), &Row::new(), &["Avi".into()], true);
    assert_eq!(&titles(&menu)[..3], ["▶ Play (4s)", "", "Avi"]);
    assert_eq!(menu[0]["action"], "play");
    assert_eq!(menu[0]["arg"], "a");
    let silent = tag_menu("a", &rows, &Row::new(), &Row::new(), &["Avi".into()], false);
    assert_eq!(titles(&silent)[0], "Avi", "no audio left: nothing to play");
}

#[test]
fn tag_menu_groups_runless_lines_within_an_hour() {
    let rows = [
        row("a", 0.0, "S1", json!({})),
        row("b", 3599.0, "S1", json!({})),
        row("c", 3601.0, "S1", json!({})),
    ];
    let menu = tag_menu("a", &rows, &Row::new(), &Row::new(), &[], false);
    assert!(
        titles(&menu).contains(&"Ignore all 2 lines by S1"),
        "{:?}",
        titles(&menu)
    );
}
