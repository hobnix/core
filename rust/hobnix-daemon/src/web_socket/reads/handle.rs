//! `_sys` of scripts/web-serve.py: the session or token, the allowlist, the role of the row, then the read. In that order, so a
//! visitor without a session learns nothing about which reads exist, and a viewer is refused an admin row before it runs.

use super::store::ReadStore;
use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{ReadOutcome, ReadRequest};
use hobnix_core::auth::{Role, actor_name};

impl ReadStore {
    /// The answer to `request`. `signin` decides who asks and whether the role of the row may read it; this store decides what is a read.
    pub fn answer(&self, signin: &Signin, request: &ReadRequest) -> ReadOutcome {
        let principal = match signin.authenticate(&request.credential, &request.client, false) {
            Ok(principal) => principal,
            Err(refusal) => return ReadOutcome::Refused { refusal },
        };
        // an empty value is no value (`parse_qs`), and the refresh button is not part of the allowlisted query
        let mut query: Vec<(&str, &str)> = request
            .query
            .iter()
            .filter(|(name, value)| !value.is_empty() && name != "fresh")
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        // whose tokens exist is for admins; everybody else sees their own
        let owner = actor_name(&principal.user);
        let words = request.words.iter().map(String::as_str).collect::<Vec<_>>();
        if words.starts_with(&["token", "list"]) && principal.role != Role::Admin {
            query.retain(|(name, _)| *name != "owner");
            query.push(("owner", &owner));
        }
        let Some((read, argv)) = self.inner.reads.resolve(&words, &query) else {
            return ReadOutcome::Unknown;
        };
        let wanted: Vec<&str> = argv.iter().map(String::as_str).collect();
        if let Err(refusal) = signin.allowed(&principal, &wanted, false, &[]) {
            return ReadOutcome::Refused { refusal };
        }
        let fetched = self.get(read, &argv, &principal.actor(), request.fresh);
        ReadOutcome::Answer {
            code: fetched.code,
            body: fetched.body,
            age: fetched.age,
            updated: None,
            status: None,
            headers: Vec::new(),
        }
    }
}
