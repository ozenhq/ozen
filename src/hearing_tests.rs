use super::*;

#[test]
fn whisper_until_you_choose() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(choose(d.path(), None), Ok(Model::Whisper));
    std::fs::write(d.path().join(CHOICE), "something else").unwrap();
    assert_eq!(choose(d.path(), None), Ok(Model::Whisper));
    assert_eq!(choose(d.path(), Some("fast")), Ok(Model::Fast));
    assert_eq!(choose(d.path(), None), Ok(Model::Fast));
    assert!(choose(d.path(), Some("faster")).is_err());
    assert_eq!(choose(d.path(), None), Ok(Model::Fast));
}

#[test]
fn my_voice_needs_its_file() {
    let d = tempfile::tempdir().unwrap();
    let offered = || menu(d.path())[2]["available"].clone();
    assert_eq!(offered(), false);
    assert!(choose(d.path(), Some("mine")).unwrap_err().contains(MINE));
    std::fs::create_dir_all(d.path().join("models/fast")).unwrap();
    std::fs::write(d.path().join(MINE), "").unwrap();
    assert_eq!(offered(), true);
    assert_eq!(choose(d.path(), Some("mine")), Ok(Model::Mine));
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
    choose(d.path(), Some("whisper")).unwrap();
    assert_eq!(health(d.path()), None);
}

#[test]
fn language_is_the_main_one() {
    assert_eq!(language("תעשה merge רק אחרי שה review עבר"), Some("he"));
    assert_eq!(language("open the קובץ in the other window"), Some("en"));
    assert_eq!(language("500"), None);
}
