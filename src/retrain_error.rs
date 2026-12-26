//! Why a retrain failed and what to do now: one error for every retrain path (`ozen retrain` and the
//! commands that retrain, `ozen merge`, sync, MCP, the Voices window). A failed retrain exits with the
//! error's own code, so a caller of the `ozen` process gets the same error back from the exit status.
use std::fmt;
use std::process::ExitStatus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetrainError {
    /// Training the voiceprints and labels stopped (src/train.rs panicked).
    Train,
    /// Matching the ignored voices stopped (src/ignore.rs panicked).
    Ignore,
    /// A child `ozen retrain` did not run, or ended without saying why (killed, an unknown exit code).
    Child(String),
}

const TRAIN: i32 = 3;
const IGNORE: i32 = 4;

impl RetrainError {
    /// The exit code `ozen` ends with for this error.
    pub fn code(&self) -> i32 {
        match self {
            RetrainError::Train => TRAIN,
            RetrainError::Ignore => IGNORE,
            RetrainError::Child(_) => 1,
        }
    }

    /// The error an `ozen` command's exit code stands for; `None` for any other failure (bad input).
    pub fn from_code(code: i32) -> Option<RetrainError> {
        match code {
            TRAIN => Some(RetrainError::Train),
            IGNORE => Some(RetrainError::Ignore),
            _ => None,
        }
    }

    /// How a child `ozen retrain` ended, as this error.
    pub fn from_child(ran: std::io::Result<ExitStatus>) -> Result<(), RetrainError> {
        match ran {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(s
                .code()
                .and_then(RetrainError::from_code)
                .unwrap_or_else(|| RetrainError::Child(format!("ozen retrain exited with {s}")))),
            Err(e) => Err(RetrainError::Child(format!("can't run ozen retrain: {e}"))),
        }
    }

    fn what(&self) -> &str {
        match self {
            RetrainError::Train => "training the voiceprints stopped",
            RetrainError::Ignore => "matching the ignored voices stopped",
            RetrainError::Child(why) => why,
        }
    }

    /// The same failure in the app's words: no command names, the app offers Retry.
    #[allow(dead_code)] // only the bar app shows it
    pub fn app_text(&self) -> &'static str {
        "Retraining didn't finish. Your changes are saved, but the voices aren't updated yet. Click Retry to try again."
    }
}

impl fmt::Display for RetrainError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "retrain did not finish ({}): the lines are saved, but the voices are not retrained. Fix the cause shown above, then run ozen retrain again.",
            self.what()
        )
    }
}

#[cfg(test)]
#[path = "retrain_error_tests.rs"]
mod tests;
