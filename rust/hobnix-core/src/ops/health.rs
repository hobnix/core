//! The reads of the health check (`hs sys health ...`, scripts/health-ack.sh and scripts/health-check.sh).

pub(crate) mod acks;
mod change;

pub(crate) use change::{HealthAck, HealthResume, HealthUnack};
pub use change::{HealthRefusal, check_for, check_id, check_note};
