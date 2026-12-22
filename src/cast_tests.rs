use super::*;

fn obj(v: Value) -> Row {
    v.as_object().unwrap().clone()
}

/// A line this Mac transcribed.
fn row(id: &str, src: &str, t: f64) -> Row {
    obj(json!({"id": crate::crdt::mint(id), "src": src, "t": t}))
}

/// A line synced from another Mac.
fn synced(id: &str, src: &str, t: f64) -> Row {
    obj(json!({"id": format!("{id}@ffffffff"), "src": src, "t": t}))
}

#[test]
fn tags_untagged_lines_by_source_from_the_meeting_start() {
    let cast = obj(
        json!({"room": {"name": "Dana", "from": 100.0}, "call": {"name": "Noa", "from": 100.0}}),
    );
    let rows = [
        row("before", "room", 99.0),
        row("first", "room", 100.0),
        row("call", "call", 150.0),
        row("ignored", "call", 160.0),
        row("note", "note", 170.0),
        row("cleared", "room", 180.0),
    ];
    let tags = obj(json!({
        crate::crdt::mint("ignored"): "Ignored",
        crate::crdt::mint("cleared"): "",
    }));
    let want: Vec<(String, String)> = [("first", "Dana"), ("call", "Noa"), ("cleared", "Dana")]
        .map(|(i, n)| (crate::crdt::mint(i), n.to_string()))
        .into();
    assert_eq!(untagged(&rows, &tags, &cast), want);
}

#[test]
fn lines_synced_from_another_mac_are_not_tagged() {
    let cast = obj(json!({"room": {"name": "Dana", "from": 100.0}}));
    let rows = [synced("theirs", "room", 150.0), row("ours", "room", 151.0)];
    let want = vec![(crate::crdt::mint("ours"), "Dana".to_string())];
    assert_eq!(untagged(&rows, &obj(json!({})), &cast), want);
}

#[test]
fn heard_at_start_is_the_newest_line_this_mac_heard() {
    let rows = [
        row("a", "room", 100.0),
        row("b", "room", 300.0),
        synced("c", "room", 900.0),
    ];
    assert_eq!(heard_at_start(&rows), 300.0);
    assert_eq!(heard_at_start(&[]), 0.0);
}

#[test]
fn a_cast_left_by_a_stopped_transcriber_clears_on_restart() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::write(CAST, r#"{"room": {"name": "Dana", "from": 100.0}}"#).unwrap();
    // The meeting ended at t=100; the transcriber restarts at t=1000 with nothing waiting.
    let last = heard_at_start(&[row("old", "room", 100.0)]);
    let cleared = clear_if_over(last, 1000.0);
    std::env::set_current_dir(back).unwrap();
    assert!(cleared.unwrap());
    assert!(!dir.path().join(CAST).exists());
}

#[test]
fn a_cast_that_cannot_be_removed_is_reported() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::create_dir(CAST).unwrap(); // remove_file fails on a directory
    let cleared = clear_if_over(0.0, 10_000.0);
    std::env::set_current_dir(back).unwrap();
    assert!(cleared.is_err());
}

#[test]
fn a_cast_set_before_the_meeting_is_kept() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::write(CAST, r#"{"room": {"name": "Dana", "from": 1000.0}}"#).unwrap();
    // The previous meeting's last line is at t=100; the cast starts at t=1000, before the next meeting's first line.
    let cleared = clear_if_over(100.0, 1001.0);
    std::env::set_current_dir(back).unwrap();
    assert!(!cleared.unwrap());
    assert!(dir.path().join(CAST).exists());
}

#[test]
fn clearing_a_source_tags_nothing() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::write(
        CAST,
        r#"{"room": {"name": "Dana", "from": 100.0}, "call": {"name": "Noa", "from": 100.0}}"#,
    )
    .unwrap();
    let line = json!({"id": crate::crdt::mint("call-line"), "src": "call", "t": 150.0, "e": [0.1]});
    std::fs::write("lines.jsonl", format!("{line}\n")).unwrap();
    let ran = cli(&["room".to_string()], 200.0);
    let tagged = dir.path().join("tags.json").exists();
    std::env::set_current_dir(back).unwrap();
    assert!(ran.is_ok());
    assert!(!tagged, "clearing room must not tag the call line");
}

#[test]
fn a_blank_name_casts_no_one() {
    let cast = obj(json!({"room": {"name": " ", "from": 0.0}}));
    assert_eq!(who(&cast, "room", 5.0), None);
}

#[test]
fn a_failed_tag_write_does_not_stop_the_transcriber() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::write(CAST, r#"{"room": {"name": "Dana", "from": 100.0}}"#).unwrap();
    std::fs::create_dir("tags.json").unwrap(); // the write cannot replace a directory
    let id = crate::crdt::mint("line");
    tag_chunk(&[(id, 150.0)], "room"); // must return, not panic
    std::env::set_current_dir(back).unwrap();
}

#[test]
fn a_failed_cast_save_is_an_error_not_a_panic() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::create_dir(CAST).unwrap(); // the save cannot replace a directory
    let ran = cli(&["room".to_string(), "Dana".to_string()], 100.0);
    std::env::set_current_dir(back).unwrap();
    assert!(ran.is_err());
}

#[test]
fn a_chunk_tags_its_lines_under_one_name_and_keeps_a_panel_tag() {
    let _cwd = crate::CWD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let back = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    std::fs::write(CAST, r#"{"room": {"name": "Dana", "from": 100.0}}"#).unwrap();
    std::fs::write("tags.json", r#"{"panel-line@ffffffff": "Noa"}"#).unwrap();
    let lines: Vec<(String, f64)> = (0..50)
        .map(|i| (crate::crdt::mint(&format!("l{i}")), 100.0 + i as f64))
        .collect();
    let by_name = named(&lines, "room", &read());
    // one name, so one tags.json write for all fifty lines
    assert_eq!(by_name.len(), 1);
    assert_eq!(by_name["Dana"].len(), 50);
    tag_chunk(&lines, "room");
    let tags: Row = serde_json::from_slice(&std::fs::read("tags.json").unwrap()).unwrap();
    std::env::set_current_dir(back).unwrap();
    assert_eq!(tags["panel-line@ffffffff"], "Noa");
    assert_eq!(
        // the stored value may be wrapped by the merge format, so match on its text
        tags.values()
            .filter(|v| v.to_string().contains("Dana"))
            .count(),
        50
    );
}
