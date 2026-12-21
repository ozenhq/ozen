use super::*;

fn obj(v: Value) -> Row {
    v.as_object().unwrap().clone()
}

fn row(id: &str, src: &str, t: f64) -> Row {
    obj(json!({"id": id, "src": src, "t": t}))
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
    let tags = obj(json!({"ignored": "Ignored", "cleared": ""}));
    let want: Vec<(String, String)> = [("first", "Dana"), ("call", "Noa"), ("cleared", "Dana")]
        .map(|(i, n)| (i.to_string(), n.to_string()))
        .into();
    assert_eq!(untagged(&rows, &tags, &cast), want);
}

#[test]
fn a_blank_name_casts_no_one() {
    let cast = obj(json!({"room": {"name": " ", "from": 0.0}}));
    assert_eq!(who(&cast, "room", 5.0), None);
}
