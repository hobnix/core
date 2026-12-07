//! The request id of a web start (ADR 0039 rule 13): keys are scoped per actor, so that two people who send the same
//! `Idempotency-Key` claim two jobs.

use super::request::RequestId;
use crate::auth::sha256_hex;

impl RequestId {
    /// The request id under which `key` of the person `user` (with the token `token`, when one was used) claims its job (JR5): a
    /// digest of the three, 64 characters of `0-9 a-f`. The same three give the same id.
    pub fn for_actor(user: &str, token: Option<&str>, key: &RequestId) -> RequestId {
        // no part can hold a NUL: the parts stay apart
        let scoped = format!("{user}\0{}\0{}", token.unwrap_or(""), key.as_str());
        RequestId::from_checked(sha256_hex(&scoped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_key_is_one_id_per_actor() {
        let key = RequestId::try_from("click-0123456789ab".to_string()).unwrap();
        let anna = RequestId::for_actor("anna", None, &key);
        assert_eq!(anna, RequestId::for_actor("anna", None, &key));
        assert_ne!(anna, RequestId::for_actor("ben", None, &key));
        assert_ne!(anna, RequestId::for_actor("anna", Some("ci"), &key));
        assert!(RequestId::try_from(anna.as_str().to_string()).is_ok());
    }
}
