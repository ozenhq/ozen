use super::*;

#[test]
fn the_default_until_you_choose() {
    let default = if cfg!(target_os = "macos") {
        Model::Whisper
    } else {
        Model::Fast
    };
    let d = tempfile::tempdir().unwrap();
    assert_eq!(choose(d.path(), None, None), Ok(default));
    std::fs::write(d.path().join(CHOICE), "something else").unwrap();
    assert_eq!(choose(d.path(), None, None), Ok(default));
    for (id, model) in [("whisper", Model::Whisper), ("fast", Model::Fast)] {
        assert_eq!(choose(d.path(), Some(id), None), Ok(model));
        assert_eq!(choose(d.path(), None, None), Ok(model));
        assert!(choose(d.path(), Some("faster"), None).is_err());
        assert_eq!(choose(d.path(), None, None), Ok(model));
    }
}

#[test]
fn my_voice_needs_its_file() {
    let d = tempfile::tempdir().unwrap();
    let offered = || menu(d.path())[2]["available"].clone();
    assert_eq!(offered(), false);
    assert!(
        choose(d.path(), Some("mine"), None)
            .unwrap_err()
            .contains(MINE)
    );
    std::fs::create_dir_all(d.path().join("models/fast")).unwrap();
    std::fs::write(d.path().join(MINE), "").unwrap();
    assert_eq!(offered(), true);
    assert_eq!(choose(d.path(), Some("mine"), None), Ok(Model::Mine));
    let on: Vec<Value> = menu(d.path())
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["on"].clone())
        .collect();
    assert_eq!(on, [false, false, true]);
}

#[test]
fn a_new_choice_clears_the_old_problem() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(health(d.path()), None);
    std::fs::write(d.path().join(PROBLEM), "Fast did not load: offline\n").unwrap();
    assert_eq!(
        health(d.path()).as_deref(),
        Some("Speech model problem: Fast did not load: offline")
    );
    choose(d.path(), Some("whisper"), None).unwrap();
    assert_eq!(health(d.path()), None);
}

#[test]
fn a_saved_server_that_does_not_parse_is_not_offered() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(SERVER), "not-a-url\n").unwrap();
    assert_eq!(menu(d.path()).as_array().unwrap().len(), 3);
    assert!(choose(d.path(), Some("server"), None).is_err());
}

#[test]
fn a_server_is_saved_then_chosen_by_id() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(
        menu(d.path()).as_array().unwrap().len(),
        3,
        "no server listed"
    );
    let url = "http://127.0.0.1:9/v1";
    assert_eq!(
        choose(d.path(), Some(url), Some("large")),
        Ok(Model::Server)
    );
    assert_eq!(
        std::fs::read_to_string(d.path().join(SERVER)).unwrap(),
        "http://127.0.0.1:9/v1 large\n"
    );
    let listed = menu(d.path());
    assert_eq!(listed.as_array().unwrap().len(), 4);
    assert_eq!(listed[3]["id"], "server");
    assert_eq!(listed[3]["on"], true);
    assert!(listed[3]["title"].as_str().unwrap().contains(url));
    assert_eq!(choose(d.path(), Some("whisper"), None), Ok(Model::Whisper));
    assert_eq!(choose(d.path(), Some("server"), None), Ok(Model::Server));
    assert_eq!(choose(d.path(), None, None), Ok(Model::Server));
    assert_eq!(menu(d.path())[3]["on"], true);
}

#[test]
fn a_server_needs_a_saved_line_and_a_valid_url() {
    let d = tempfile::tempdir().unwrap();
    let err = choose(d.path(), Some("server"), None).unwrap_err();
    assert!(err.contains("ozen model <url>"), "{err}");
    assert!(choose(d.path(), Some("ftp://stt.example.com"), None).is_err());
    assert!(choose(d.path(), Some("https://stt.example.com"), Some("a b")).is_err());
    assert!(choose(d.path(), Some("fast"), Some("large")).is_err());
    assert_eq!(choose(d.path(), None, None), Ok(DEFAULT));
    assert_eq!(health(d.path()), None);
}

#[test]
fn an_unknown_model_with_a_password_is_not_echoed() {
    let d = tempfile::tempdir().unwrap();
    let err = choose(d.path(), Some("ftp://user:hunter2@stt.example.com"), None).unwrap_err();
    assert!(!err.contains("hunter2"), "{err}");
    assert!(err.contains("ftp://***@stt.example.com"), "{err}");
}

#[test]
fn language_is_the_main_one() {
    assert_eq!(language("תעשה merge רק אחרי שה review עבר"), Some("he"));
    assert_eq!(language("open the קובץ in the other window"), Some("en"));
    assert_eq!(language("500"), None);
}
