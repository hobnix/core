//! Job store: one JSON record per job in a directory (docs/adr/0004-job-record.md, strangler step #137).
//!
//! The contract is scripts/job-record.py, byte for byte: the same file names, the same JSON layout, the same
//! messages. Where that program does something that looks accidental it is mirrored on purpose (marked "mirrored").
//! The two things that touch the machine, `systemctl is-active` and the boot time, sit behind [`System`] so tests use fakes.
//! A core job's new details (ADR 0038 JR4) are in `<id>.details`, mode 0600; the record keeps its layout.

mod actor_request;
mod back;
mod create;
mod details;
mod failure;
mod job_id;
mod list;
mod moved;
mod query;
mod question;
mod reconcile;
mod record;
mod report;
mod request;
mod retention;
mod stamp;
mod store;
mod system;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) mod timestamp;
mod transitions;
mod unit;

pub use back::JobsBack;
pub use create::{KINDS, NewJob, SOURCES};
pub use details::{
    AfterInterruptNote, DETAILS_BYTES, DETAILS_VERSION, DetailTarget, Details, DetailsFault,
};
pub use job_id::valid_id;
pub use list::ListRequest;
pub use question::{ASK_KINDS, Question};
pub use reconcile::{ActiveJob, DeadEnd, Ended, Reconciled};
pub use record::{Cancel, ErrorInfo, Progress, Record, Step, Waiting};
pub use request::{Claimed, REQUEST_ID_SECONDS, RequestId};
pub use retention::{KEEP_COUNT, KEEP_DAYS};
pub use store::Store;
pub use system::System;
pub use timestamp::{format_iso, now_whole_seconds, parse_iso};
pub use unit::START_GRACE_SECONDS;
