//! What a stop request gets, by the class of the running step (OP11, JR18).

use crate::Error;
use crate::ops::CancelClass;

/// What a stop request gets for a step of this class (OP11, JR18). No force stop exists.
#[derive(Debug)]
pub enum CancelVerdict {
    /// The job stops at once.
    StopNow,
    /// The job stops at its next safe point.
    AtNextSafePoint,
    /// The request is refused; the error says why.
    Refused(Error),
}

/// The verdict on a stop request for `operation` while a step of `class` runs.
pub fn verdict(class: CancelClass, operation: &str) -> CancelVerdict {
    match class {
        CancelClass::Now => CancelVerdict::StopNow,
        CancelClass::AtSafePoint => CancelVerdict::AtNextSafePoint,
        CancelClass::Never => CancelVerdict::Refused(Error::refused(format!(
            "{operation} cannot be stopped in this step; it ends by itself"
        ))),
    }
}
