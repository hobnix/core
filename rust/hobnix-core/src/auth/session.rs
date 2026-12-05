//! Browser sessions (web-serve.py `Sessions`): the cookie token, its hash (the key in sessions.json), its public id and its CSRF token.

use super::{base64url, same_secret, sha256_hex};
use crate::Secret;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// The value of the `hs_session` cookie; `Debug` never shows it.
pub struct SessionToken(Secret);

impl SessionToken {
    /// The token of 32 random bytes (Python `secrets.token_urlsafe(32)`: 43 characters).
    pub fn from_random(bytes: [u8; 32]) -> SessionToken {
        SessionToken(Secret::new(base64url(&bytes)))
    }

    /// A token a browser sent.
    pub fn from_cookie(value: impl Into<String>) -> SessionToken {
        SessionToken(Secret::new(value))
    }

    /// The cookie value; only for the `Set-Cookie` header.
    pub fn expose(&self) -> &str {
        self.0.expose()
    }

    /// The key of this session in sessions.json.
    pub fn hash(&self) -> String {
        session_hash(self.expose())
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(***)")
    }
}

/// sha256 hex of the cookie token: the key of the session in sessions.json.
pub fn session_hash(token: &str) -> String {
    sha256_hex(token)
}

/// The public name of a session: the first 16 hex characters of its hash. Never the token.
pub fn sid(token: &str) -> String {
    session_hash(token).chars().take(16).collect()
}

/// The CSRF token of a session: base64url of the first 24 bytes of sha256(`csrf:` + token), 32 characters. Derived, so a session restored
/// from its hash hands out the same one.
pub fn csrf_for(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"csrf:");
    hasher.update(token.as_bytes());
    let digest = hasher.finalize();
    base64url(digest.get(..24).unwrap_or_default())
}

/// True when `sent` (the `X-CSRF-Token` header) is the CSRF token of the session; constant time.
pub fn csrf_ok(token: &str, sent: &str) -> bool {
    same_secret(&csrf_for(token), sent)
}

/// A row of sessions.json, keys and order as web-serve.py writes them; `role` is missing in old files, `fp` only on local sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    /// The signed-in name (`WORKGROUP\user` for the domain).
    pub user: String,
    /// `domain` or `local`.
    pub realm: String,
    /// The role word; see `Role::from_session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Seconds since 1970 of the sign-in.
    pub created: f64,
    /// Seconds since 1970 of the last request.
    pub seen: f64,
    /// The client address at sign-in.
    #[serde(default)]
    pub ip: String,
    /// The short browser name.
    #[serde(default)]
    pub ua: String,
    /// sha256 of the local password field at sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fp: Option<String>,
}

impl SessionRecord {
    /// True while the session lives: not idle longer than `idle`, not older than `max_age` (seconds), and not a domain session while the
    /// storage is locked (dc1 is down then).
    pub fn is_live(&self, now: f64, idle: f64, max_age: f64, locked: bool) -> bool {
        !(now - self.seen > idle
            || now - self.created > max_age
            || (locked && self.realm == "domain"))
    }
}
