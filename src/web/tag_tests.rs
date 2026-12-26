use super::*;
use std::cell::RefCell;

#[test]
fn ignore_all_writes_every_line_and_runs_retrain_once() {
    let _cwd = crate::CWD.lock().unwrap_or_else(PoisonError::into_inner);
    let back = std::env::current_dir().unwrap();
    let d = tempfile::tempdir().unwrap();
    std::env::set_current_dir(d.path()).unwrap();
    let lines: String = (0..500)
        .map(|i| {
            let row = json!({"id": format!("r{i:03}"), "t": i as f64, "run": 1, "spk": "S1", "text": "hi"});
            format!("{row}\n")
        })
        .collect();
    fs::write("lines.jsonl", lines).unwrap();
    let calls = RefCell::new(Vec::new());
    let run = |args: &[&str]| -> io::Result<Out> {
        calls
            .borrow_mut()
            .push(args.iter().map(ToString::to_string).collect::<Vec<_>>());
        Ok(Out {
            ok: true,
            out: String::new(),
            err: String::new(),
        })
    };
    let (status, _, _) = tag(br#"{"ignore":"r000","all":true}"#, run);
    let tags = read_map(TAGS);
    std::env::set_current_dir(back).unwrap();
    assert_eq!(status, 200);
    assert_eq!(*calls.borrow(), vec![vec!["retrain".to_string()]]);
    assert_eq!(tags.len(), 500);
}

/// Runs `f` in a new folder that holds one line, `r000`. The folder is left again before this returns.
fn in_folder<T>(f: impl FnOnce() -> T) -> T {
    let _cwd = crate::CWD.lock().unwrap_or_else(PoisonError::into_inner);
    let back = std::env::current_dir().unwrap();
    let d = tempfile::tempdir().unwrap();
    std::env::set_current_dir(d.path()).unwrap();
    let row = json!({"id": "r000", "t": 0.0, "run": 1, "spk": "S1", "text": "hi"});
    fs::write("lines.jsonl", format!("{row}\n")).unwrap();
    let out = f();
    std::env::set_current_dir(back).unwrap();
    out
}

#[test]
fn a_corrupt_tags_json_refuses_the_tag_and_writes_nothing() {
    let (status, body, kept) = in_folder(|| {
        fs::write("tags.json", "{not json").unwrap();
        let run =
            |_: &[&str]| -> io::Result<Out> { unreachable!("retrain runs only after a save") };
        let (status, _, body) = tag(br#"{"id":"r000","name":"Ana"}"#, run);
        (status, body, fs::read_to_string("tags.json").unwrap())
    });
    assert_eq!(status, 500);
    assert_eq!(
        String::from_utf8(body).unwrap(),
        error::App::TagsFile.to_string()
    );
    assert_eq!(kept, "{not json");
}

#[test]
fn a_failed_retrain_sends_its_sentence_and_no_stderr() {
    let (status, body) = in_folder(|| {
        let run = |_: &[&str]| -> io::Result<Out> {
            Ok(Out {
                ok: false,
                out: String::new(),
                err: "SECRET-STDERR".into(),
            })
        };
        let (status, _, body) = tag(br#"{"ignore":"r000","all":false}"#, run);
        (status, body)
    });
    let text = String::from_utf8(body).unwrap();
    assert_eq!(status, 500);
    assert!(!text.contains("SECRET-STDERR"), "{text}");
    assert_eq!(text, error::App::Retrain.to_string());
}
