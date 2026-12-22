//! A fake of the API tokens: what a test puts in is what it gets.

use crate::system::fake::Changes;
use crate::system::tokens::{TokenRequest, Tokens};
use std::collections::BTreeMap;

/// The fake [`Tokens`].
#[derive(Debug, Clone, Default)]
pub struct FakeTokens {
    /// The owner of each token, by its name.
    pub owners: BTreeMap<String, String>,
    /// The sentence of the store when it refuses any new token; None accepts every one.
    pub problem: Option<String>,
    /// Who and what each new token was asked for, as the plan asked the store: `<name> <owner> <realm> <role> <days> <cap>`.
    pub asked: Changes,
}

impl Tokens for FakeTokens {
    fn problem(&self, request: &TokenRequest<'_>) -> Option<String> {
        self.asked.record(format!(
            "{} {} {} {} {} {}",
            request.name,
            request.owner,
            request.realm,
            request.role,
            request.days,
            request.cap.unwrap_or("-")
        ));
        self.problem.clone()
    }

    fn owner_of(&self, name: &str) -> Option<String> {
        self.owners.get(name).cloned()
    }
}
