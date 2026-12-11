//! The `plan` and `start` lines of the socket (#1431 step 3b): the body of `POST /api/plan` and `POST /api/start` of
//! scripts/web-serve.py as hobnix-web hands it on, with the credential and the client address. hobnixd checks the cookie or token, the
//! CSRF token, the role and the allowlist; hobnix-web never decides any of it. Every object refuses unknown fields.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{AuthOutcome, Credential, Presented};

/// A plan: the fields of the body, as the client sent them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    /// The cookie (with its CSRF token) or bearer token of the request.
    pub credential: Credential,
    /// The client address after the proxy rules (the throttle key).
    pub client: String,
    /// The area of the allowlist `CHANGES`.
    pub area: String,
    /// The arguments; the allowlist decides whether they name a change.
    pub args: Vec<String>,
    /// The typed name; the change script checks it.
    #[serde(default)]
    pub confirm: Option<String>,
    /// One line for the script's input (a password, an answer).
    #[serde(default)]
    pub stdin: Option<Presented>,
    /// The file manager's selection.
    #[serde(default)]
    pub selection: Option<Vec<String>>,
    /// A docker app document or a package draft.
    #[serde(default)]
    pub document: Option<Value>,
}

/// A start: the fields of a plan and the `Idempotency-Key` header.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    /// As [`PlanRequest::credential`].
    pub credential: Credential,
    /// As [`PlanRequest::client`].
    pub client: String,
    /// As [`PlanRequest::area`].
    pub area: String,
    /// As [`PlanRequest::args`].
    pub args: Vec<String>,
    /// As [`PlanRequest::confirm`].
    #[serde(default)]
    pub confirm: Option<String>,
    /// As [`PlanRequest::stdin`].
    #[serde(default)]
    pub stdin: Option<Presented>,
    /// As [`PlanRequest::selection`].
    #[serde(default)]
    pub selection: Option<Vec<String>>,
    /// As [`PlanRequest::document`].
    #[serde(default)]
    pub document: Option<Value>,
    /// The `Idempotency-Key` header, when the client sent one.
    #[serde(default)]
    pub request_id: Option<String>,
}

impl StartRequest {
    /// The change, and the request id apart from it.
    pub fn split(self) -> (PlanRequest, Option<String>) {
        let change = PlanRequest {
            credential: self.credential,
            client: self.client,
            area: self.area,
            args: self.args,
            confirm: self.confirm,
            stdin: self.stdin,
            selection: self.selection,
            document: self.document,
        };
        (change, self.request_id)
    }
}

/// Only the area: arguments, selection and document stay out of logs (a document holds the `.env` of an app).
impl fmt::Debug for PlanRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlanRequest")
            .field("area", &self.area)
            .finish_non_exhaustive()
    }
}

/// As [`PlanRequest`]: only the area.
impl fmt::Debug for StartRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartRequest")
            .field("area", &self.area)
            .finish_non_exhaustive()
    }
}

/// hobnixd's answer to a [`PlanRequest`] or a [`StartRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "lowercase", deny_unknown_fields)]
pub enum ChangeOutcome {
    /// The HTTP answer: 200 with the lines of the script, 400 or 409.
    Answer {
        /// The HTTP status.
        code: u16,
        /// The JSON body.
        body: Value,
    },
    /// The credential, the CSRF token or the role was refused (an [`AuthOutcome::Refused`]).
    Refused {
        /// The refusal.
        refusal: AuthOutcome,
    },
}
