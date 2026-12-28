use super::RetrainError;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

#[test]
fn cli_message_says_what_stopped_and_what_to_do() {
    let e = RetrainError::Ignore.to_string();
    assert!(e.contains("matching the ignored voices stopped"), "{e}");
    assert!(e.contains("the lines are saved"), "{e}");
    assert!(e.ends_with("then run ozen retrain again."), "{e}");
    assert!(
        RetrainError::Train
            .to_string()
            .contains("training the voiceprints stopped")
    );
}

#[test]
fn app_text_names_no_command() {
    let t = RetrainError::Train.app_text();
    assert!(!t.contains("ozen"), "{t}");
    assert!(t.contains("Retry"), "{t}");
}

#[test]
fn exit_codes_map_back_to_the_same_error() {
    for e in [RetrainError::Train, RetrainError::Ignore] {
        assert_eq!(RetrainError::from_code(e.code()), Some(e));
    }
    for other in [0, 1, 2, -1] {
        assert_eq!(RetrainError::from_code(other), None, "{other}");
    }
}

#[test]
fn a_child_retrain_maps_to_the_error() {
    let exited = |code: i32| Ok(ExitStatus::from_raw(code << 8)); // wait status: exit code in the high byte
    assert_eq!(RetrainError::from_child(exited(0)), Ok(()));
    assert_eq!(
        RetrainError::from_child(exited(RetrainError::Ignore.code())),
        Err(RetrainError::Ignore)
    );
    assert!(matches!(
        RetrainError::from_child(exited(9)),
        Err(RetrainError::Child(_))
    ));
    assert!(matches!(
        RetrainError::from_child(Ok(ExitStatus::from_raw(9))), // killed by SIGKILL
        Err(RetrainError::Child(_))
    ));
    assert!(matches!(
        RetrainError::from_child(Err(std::io::Error::other("no binary"))),
        Err(RetrainError::Child(_))
    ));
}
