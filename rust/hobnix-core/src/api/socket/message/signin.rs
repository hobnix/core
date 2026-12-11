//! The sign-in lines of the socket (#1430): what hobnix-web asks about a cookie or a bearer token and what hobnixd answers. Secrets on
//! these lines are [`SecretField`]s: a JSON string on the wire, `***` in `Debug`, no `Display`. Every object refuses unknown and
//! repeated fields.

use std::fmt;

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};

use crate::Secret;
use crate::auth::Role;
use crate::auth::first_run::{MAX_PASSWORD, password_problem};

/// The longest cookie value, CSRF token or `Authorization` header on a line: the body limit of the web service.
pub const MAX_PRESENTED: usize = 4096;

/// A secret text of at most `MAX` characters on a socket line.
pub struct SecretField<const MAX: usize>(Secret);

/// A password as the browser sent it (login and setup): at most 256 characters.
pub type Password = SecretField<MAX_PASSWORD>;
/// A cookie value, CSRF token or `Authorization` header as the client sent it.
pub type Presented = SecretField<MAX_PRESENTED>;

impl<const MAX: usize> SecretField<MAX> {
    /// The text, `None` when it is longer than `MAX` characters.
    pub fn new(value: impl Into<String>) -> Option<SecretField<MAX>> {
        let value = value.into();
        (value.chars().count() <= MAX).then(|| SecretField(Secret::new(value)))
    }

    /// The text; only for the check it is for.
    pub fn expose(&self) -> &str {
        self.0.expose()
    }

    /// The text as a [`Secret`].
    pub fn into_secret(self) -> Secret {
        self.0
    }
}

impl Password {
    /// `None` when the first setup may set this password, else the sentence to show (no control characters, 10 to 256 characters).
    pub fn setup_problem(&self) -> Option<&'static str> {
        password_problem(self.expose())
    }
}

impl<const MAX: usize> fmt::Debug for SecretField<MAX> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl<const MAX: usize> Serialize for SecretField<MAX> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.expose())
    }
}

impl<'de, const MAX: usize> Deserialize<'de> for SecretField<MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<SecretField<MAX>, D::Error> {
        deserializer.deserialize_string(SecretVisitor::<MAX>)
    }
}

/// Reads a [`SecretField`]; its errors never quote the text.
struct SecretVisitor<const MAX: usize>;

impl<const MAX: usize> Visitor<'_> for SecretVisitor<MAX> {
    type Value = SecretField<MAX>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a string of at most {MAX} characters")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<SecretField<MAX>, E> {
        self.visit_string(v.to_owned())
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<SecretField<MAX>, E> {
        SecretField::new(v)
            .ok_or_else(|| E::custom(format!("a secret is at most {MAX} characters")))
    }
}

/// What a client presented.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Credential {
    /// The `hs_session` cookie and, on a change, the `X-CSRF-Token` header.
    Cookie {
        /// The cookie value.
        token: Presented,
        /// The `X-CSRF-Token` header; none on a reading request.
        #[serde(default)]
        csrf: Option<Presented>,
    },
    /// The whole `Authorization` header (`Bearer hn_...`).
    Bearer {
        /// The header as sent.
        header: Presented,
    },
}

/// hobnix-web asks whether a request may run: who presented what, from where, for which row.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthRequest {
    /// The cookie or token of the request.
    pub credential: Credential,
    /// The client address after the proxy rules of ADR 0037 rule 3 (the throttle key).
    pub client: String,
    /// The command words of the row the request runs (scripts/lib/sys-roles.tsv); empty for a page that only needs a session.
    pub words: Vec<String>,
    /// True for a request that changes something (POST).
    pub change: bool,
}

/// hobnixd's answer to an [`AuthRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "lowercase", deny_unknown_fields)]
pub enum AuthOutcome {
    /// The request may run as this person.
    Allowed {
        /// The signed-in name (`WORKGROUP\user` for the domain) or the token's owner.
        user: String,
        /// `domain` or `local`.
        realm: String,
        /// The role the request runs with (for a token: the lower of the token's and its owner's).
        role: Role,
        /// The `HS_ACTOR` value for the audit log.
        actor: String,
    },
    /// The request is refused with this HTTP answer (the texts of web-serve.py).
    Refused {
        /// The HTTP status.
        status: u16,
        /// The `error` of the JSON body.
        error: String,
        /// Seconds for `Retry-After` (429 only). The body carries them as `retry_after` too, except on a refused token (`bearer`).
        #[serde(default)]
        retry_after: Option<u64>,
        /// True when the answer carries `WWW-Authenticate: Bearer`.
        #[serde(default)]
        bearer: bool,
        /// The role the row needs, the body's `required` (a refusal of the role check only).
        #[serde(default)]
        required: Option<Role>,
        /// The role the request has, the body's `role` (a refusal of the role check only).
        #[serde(default)]
        role: Option<Role>,
    },
}
