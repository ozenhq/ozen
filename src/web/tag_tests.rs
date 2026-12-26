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
