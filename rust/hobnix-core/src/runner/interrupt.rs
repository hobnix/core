//! The line a person reads about an interrupted job (OP12). Nothing here starts a job.

use crate::ops::AfterInterrupt;

/// One English line: what a person may do after the job was interrupted.
pub fn after_interrupt_line(after: AfterInterrupt) -> String {
    match after {
        AfterInterrupt::SafeToRepeat => "You can start it again with the same input.".to_string(),
        AfterInterrupt::InspectFirst { how } => {
            format!("Check this before you start it again: {how}")
        }
    }
}
