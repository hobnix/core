//! The contract of the Core API (docs/adr/0039-core-api-contract.md rule 17) as plain data: the tier of a route, `api-level`, the error
//! object, the frames of the event stream and the request id of a start. HTTP status, headers and server-sent events are written by
//! hobnix-web; this module has no network code.

pub mod allow;
mod error;
mod frame;
mod idempotency;
mod level;
mod routes;
pub mod socket;
mod tier;

pub use error::{ErrorBody, REQUEST_ID_MISSING, REQUEST_ID_REUSED, UNKNOWN_FIELD};
pub use frame::{DomainEvent, Frame};
pub use idempotency::IdempotencyKey;
pub use level::API_LEVEL;
pub use routes::{Method, Route, routes};
pub use tier::Tier;

#[cfg(test)]
mod tests;
