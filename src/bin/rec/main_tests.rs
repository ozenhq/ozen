use super::retryable;
use screencapturekit::error::{SCError, SCStreamErrorCode as C};

#[test]
fn only_permission_errors_end_the_recorder() {
    let e = SCError::from_stream_error_code;
    assert!(!retryable(&e(C::UserDeclined)));
    assert!(!retryable(&e(C::MissingEntitlements)));
    // Seen live on wake from display sleep: "Stream failed to start audio".
    assert!(retryable(&e(C::FailedToStartAudioCapture)));
    assert!(retryable(&e(C::FailedToStartMicrophoneCapture)));
    assert!(retryable(&e(C::NoCaptureSource)));
    assert!(retryable(&e(C::InternalError)));
}
