use super::*;
use std::cell::RefCell;

fn done(out: &str) -> io::Result<Out> {
    Ok(Out {
        ok: true,
        out: out.into(),
        err: String::new(),
    })
}

/// A fake `ozen`: `status` is the recorder's state, `mic` the meeting app on the mic, and `start_err` makes
/// `start` fail with that stderr. Every command it runs goes to `log`.
fn fake<'a>(
    log: &'a RefCell<Vec<String>>,
    status: &'a str,
    mic: Option<&'a str>,
    start_err: Option<&'a str>,
) -> impl Fn(&[&str]) -> io::Result<Out> + 'a {
    move |args: &[&str]| {
        log.borrow_mut().push(args[0].to_string());
        match args[0] {
            "status" => done(status),
            "mic" => done(&json!({ "app": mic }).to_string()),
            "start" => match start_err {
                Some(err) => Ok(Out {
                    ok: false,
                    out: String::new(),
                    err: err.into(),
                }),
                None => done(""),
            },
            _ => done(""),
        }
    }
}

fn ran(log: &RefCell<Vec<String>>) -> String {
    log.borrow().join(" ")
}

fn text(slot: &Option<error::App>) -> Option<String> {
    slot.as_ref().map(ToString::to_string)
}

#[test]
fn meetings_starts_on_a_meeting_and_stops_after_the_grace() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    tick(
        &st,
        Ok("meetings"),
        1000.0,
        100.0,
        true,
        fake(&log, "stopped", Some("Zoom"), None),
    );
    assert_eq!(ran(&log), "status mic start");
    log.borrow_mut().clear();
    // the mic drops for a moment: still the same meeting, nothing to do
    tick(
        &st,
        Ok("meetings"),
        1010.0,
        110.0,
        true,
        fake(&log, "recording", None, None),
    );
    assert_eq!(ran(&log), "status mic");
    log.borrow_mut().clear();
    let after = 1000.0 + crate::auto::MEETING_GRACE + 1.0;
    tick(
        &st,
        Ok("meetings"),
        after,
        130.0,
        true,
        fake(&log, "recording", None, None),
    );
    assert_eq!(ran(&log), "status mic stop");
}

#[test]
fn the_first_decision_never_stops_a_recording() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    tick(
        &st,
        Ok("meetings"),
        1000.0,
        100.0,
        true,
        fake(&log, "recording", None, None),
    );
    assert_eq!(ran(&log), "status mic");
    assert!(lock(&st).memory.adopted);
}

#[test]
fn a_manual_stop_sticks_while_the_meeting_goes_on() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    tick(
        &st,
        Ok("meetings"),
        1000.0,
        100.0,
        true,
        fake(&log, "recording", Some("Zoom"), None),
    );
    log.borrow_mut().clear();
    // the user pressed Stop: the meeting still holds the mic, and nothing starts again
    tick(
        &st,
        Ok("meetings"),
        1002.0,
        102.0,
        true,
        fake(&log, "stopped", Some("Zoom"), None),
    );
    assert_eq!(ran(&log), "status mic");
}

#[test]
fn a_failed_start_is_kept_until_a_command_works() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    let fail = fake(&log, "stopped", Some("Zoom"), Some("no microphone"));
    tick(&st, Ok("meetings"), 1000.0, 100.0, true, fail);
    let kept = text(&lock(&st).failed).expect("the failed start");
    assert!(
        kept.starts_with("Automatic start failed: no microphone."),
        "{kept}"
    );
    // the meeting ends: the stop works and clears the error
    tick(
        &st,
        Ok("meetings"),
        1100.0,
        200.0,
        true,
        fake(&log, "recording", None, None),
    );
    assert_eq!(text(&lock(&st).failed), None);
}

#[test]
fn a_failure_without_a_reason_says_where_the_details_are() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    tick(
        &st,
        Ok("meetings"),
        1000.0,
        100.0,
        true,
        fake(&log, "stopped", Some("Zoom"), Some("")),
    );
    let kept = text(&lock(&st).failed).expect("the failed start");
    assert!(
        kept.contains("the window where `ozen app` runs has the details"),
        "{kept}"
    );
}

#[test]
fn the_reason_of_a_failed_start_comes_from_stdout_when_stderr_is_empty() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    let run = |args: &[&str]| -> io::Result<Out> {
        log.borrow_mut().push(args[0].to_string());
        match args[0] {
            "status" => done("stopped"),
            "mic" => done(r#"{"app":"Zoom"}"#),
            _ => Ok(Out {
                ok: false,
                out: "no microphone on stdout".into(),
                err: String::new(),
            }),
        }
    };
    tick(&st, Ok("meetings"), 1000.0, 100.0, true, run);
    let kept = text(&lock(&st).failed).expect("the failed start");
    assert!(kept.contains("no microphone on stdout"), "{kept}");
}

#[test]
fn a_crash_text_is_not_a_reason() {
    let crashed = Out {
        ok: false,
        out: String::new(),
        err: "thread 'main' panicked at src/x.rs".into(),
    };
    assert_eq!(crashed.reason(), None);
    let silent = Out {
        ok: false,
        out: String::new(),
        err: String::new(),
    };
    assert_eq!(silent.reason(), None);
}

#[test]
fn a_failed_status_is_kept_until_it_works_again() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    let broken = |args: &[&str]| -> io::Result<Out> {
        log.borrow_mut().push(args[0].to_string());
        Ok(Out {
            ok: false,
            out: String::new(),
            err: "no recorder".into(),
        })
    };
    tick(&st, Ok("meetings"), 1000.0, 100.0, true, broken);
    assert_eq!(ran(&log), "status");
    let kept = text(&lock(&st).check).expect("the status check");
    assert!(
        kept.contains("`ozen status`") && kept.contains("no recorder"),
        "{kept}"
    );
    assert_eq!(text(&lock(&st).failed), None);
    assert_eq!(lock(&st).memory, Memory::default());
    // still broken on the next tick: the same error stays
    tick(&st, Ok("meetings"), 1002.0, 102.0, true, broken);
    assert_eq!(text(&lock(&st).check).as_deref(), Some(kept.as_str()));
    // it works again: the error is cleared
    log.borrow_mut().clear();
    tick(
        &st,
        Ok("meetings"),
        1004.0,
        104.0,
        true,
        fake(&log, "stopped", None, None),
    );
    assert_eq!(text(&lock(&st).check), None);
}

#[test]
fn a_failed_mic_runs_nothing_and_keeps_the_memory() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    let mic_busy = |args: &[&str]| -> io::Result<Out> {
        log.borrow_mut().push(args[0].to_string());
        match args[0] {
            "status" => done("stopped"),
            _ => Ok(Out {
                ok: false,
                out: String::new(),
                err: "mic busy".into(),
            }),
        }
    };
    tick(&st, Ok("meetings"), 1000.0, 100.0, true, mic_busy);
    assert_eq!(ran(&log), "status mic");
    let kept = text(&lock(&st).check).expect("the mic check");
    assert!(
        kept.contains("`ozen mic`") && kept.contains("mic busy"),
        "{kept}"
    );
    assert_eq!(text(&lock(&st).failed), None);
    assert_eq!(lock(&st).memory, Memory::default());
}

#[test]
fn a_mic_answer_that_is_not_json_runs_nothing() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    let garbled = |args: &[&str]| -> io::Result<Out> {
        log.borrow_mut().push(args[0].to_string());
        done(if args[0] == "status" {
            "stopped"
        } else {
            "Zoom holds it"
        })
    };
    tick(&st, Ok("meetings"), 1000.0, 100.0, true, garbled);
    assert_eq!(ran(&log), "status mic");
    let kept = text(&lock(&st).check).expect("the mic check");
    assert!(kept.contains("not JSON"), "{kept}");
    assert_eq!(lock(&st).memory, Memory::default());
}

#[test]
fn a_mode_file_that_cannot_be_read_runs_nothing() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    let unreadable = io::Error::other("permission denied");
    tick(
        &st,
        Err(unreadable),
        1000.0,
        100.0,
        true,
        fake(&log, "stopped", Some("Zoom"), None),
    );
    assert_eq!(ran(&log), "");
    let kept = text(&lock(&st).check).expect("the mode read");
    assert!(kept.contains("permission denied"), "{kept}");
    assert_eq!(lock(&st).memory, Memory::default());
}

#[test]
fn the_mic_is_asked_only_when_watched() {
    let (st, log) = (Mutex::new(State::default()), RefCell::new(Vec::new()));
    tick(
        &st,
        Ok("meetings"),
        1000.0,
        100.0,
        false,
        fake(&log, "stopped", Some("Zoom"), None),
    );
    assert_eq!(ran(&log), "status");
}

#[test]
fn the_check_error_comes_first_then_the_kept_failure() {
    let mut st = State {
        failed: Some(error::App::AutoCommand("stop", Some("busy".into()))),
        ..State::default()
    };
    assert_eq!(health_lines(&st, Some("always"), true).len(), 1);
    st.check = Some(error::App::AutoCheck("`ozen mic`", None));
    let lines = health_lines(&st, Some("always"), true);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("`ozen mic`"), "{lines:?}");
}

#[test]
fn meetings_off_windows_gets_the_warning_and_windows_does_not() {
    let st = State::default();
    assert_eq!(health_lines(&st, Some("meetings"), false), [WARNING]);
    assert!(health_lines(&st, Some("meetings"), true).is_empty());
    assert!(health_lines(&st, Some("always"), false).is_empty());
}
