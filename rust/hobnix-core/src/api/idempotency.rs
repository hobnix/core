//! The `Idempotency-Key` header of a start (ADR 0039 rule 13).

use crate::jobs::RequestId;
use crate::{Error, Result};

/// The shortest key a caller may send; the request id behind it may be shorter (the web sends its own ids).
const KEY_MIN: usize = 16;
/// The longest key.
const KEY_MAX: usize = 64;

/// The value of the `Idempotency-Key` header: 16 to 64 characters of `A-Z a-z 0-9 - _`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    /// Check the text of the header.
    ///
    /// # Errors
    /// `Refused` when the text is shorter than 16 or longer than 64 characters, or holds another character.
    pub fn parse(text: &str) -> Result<IdempotencyKey> {
        // the length first: a long text is refused before its characters are looked at
        let allowed =
            |character: char| character.is_ascii_alphanumeric() || matches!(character, '-' | '_');
        if !(KEY_MIN..=KEY_MAX).contains(&text.len()) || !text.chars().all(allowed) {
            return Err(Error::refused("bad idempotency key"));
        }
        Ok(IdempotencyKey(text.to_string()))
    }

    /// The key as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The request id of the job store (ADR 0038 JR5) that this key names: every key is one (the same characters, a narrower length).
    pub fn into_request_id(self) -> RequestId {
        RequestId::from_checked(self.0)
    }
}
