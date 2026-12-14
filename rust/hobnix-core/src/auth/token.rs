//! API tokens (ADR 0012 decisions 4 to 6, D4): `hn_` + base64url of 32 random bytes; the id is the first 8 of the 43 characters; only the
//! sha256 of the whole token is stored. The rules of `scripts/token_store.py`, with its sentences.

use super::role::Role;
use super::{base64url, same_secret, sha256_hex};
use crate::Secret;
use crate::pair::Random;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The start of every token.
pub const PREFIX: &str = "hn_";
/// Days a token lives when nobody says.
pub const DEFAULT_DAYS: i64 = 90;
/// The longest life of a token in days.
pub const MAX_DAYS: i64 = 365;

/// A whole token; `Debug` never shows it.
pub struct ApiToken(Secret);

impl ApiToken {
    /// The token of 32 random bytes.
    pub fn from_random(bytes: [u8; 32]) -> ApiToken {
        ApiToken(Secret::new(format!("{PREFIX}{}", base64url(&bytes))))
    }

    /// A new token from the random source.
    ///
    /// # Errors
    /// `Failed` when the source cannot give 32 bytes: no token then, never one from a clock.
    pub fn generate(random: &mut dyn Random) -> crate::Result<ApiToken> {
        let mut bytes = [0u8; 32];
        random.fill(&mut bytes)?;
        Ok(ApiToken::from_random(bytes))
    }

    /// The text that is shown once.
    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

impl fmt::Debug for ApiToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiToken(***)")
    }
}

/// True for text of the shape `hn_` + 43 base64url characters.
pub fn is_token(text: &str) -> bool {
    text.strip_prefix(PREFIX).is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    })
}

/// The id of a token: the 8 characters after the prefix ("" for a text that is too short).
pub fn token_id(token: &str) -> &str {
    token
        .get(PREFIX.len()..PREFIX.len() + 8)
        .or_else(|| token.get(PREFIX.len()..))
        .unwrap_or("")
}

/// sha256 hex of the whole token.
pub fn token_hash(token: &str) -> String {
    sha256_hex(token)
}

/// A row of api-tokens.json. Unknown fields are allowed (older and newer files load); `scopes` is written empty and never checked (D4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRecord {
    /// The first 8 characters after the prefix.
    pub id: String,
    /// The name its owner gave it.
    pub name: String,
    /// The owner in the audit form (`WORKGROUP_user` for the domain).
    pub owner: String,
    /// `domain` or `local`.
    pub realm: String,
    /// The role word of the token.
    pub role: String,
    /// sha256 hex of the whole token.
    pub hash: String,
    /// Seconds since 1970 of the creation.
    pub created: i64,
    /// Seconds since 1970 when it stops working.
    pub expires: i64,
    /// Always empty in 0.15; nothing checks it (ADR 0039 D4).
    #[serde(default)]
    pub scopes: Vec<String>,
}

impl TokenRecord {
    /// True when this row is the one of `token` (constant time over the hash).
    pub fn matches(&self, token: &str) -> bool {
        same_secret(&self.hash, &token_hash(token))
    }
}

fn name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|character| character.is_ascii_alphanumeric())
        && name.chars().count() <= 40
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

/// The name of a token.
///
/// # Errors
/// The sentence of `token_store.py`.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name_ok(name) {
        Ok(())
    } else {
        Err(
            "The name is 1 to 40 letters, digits, dot, dash or underscore, and starts with a letter or digit.",
        )
    }
}

/// The owner of a token.
///
/// # Errors
/// The sentence of `token_store.py`.
pub fn check_owner(owner: &str) -> Result<(), &'static str> {
    let mut chars = owner.chars();
    let ok = chars
        .next()
        .is_some_and(|character| character.is_ascii_alphanumeric())
        && owner.chars().count() <= 128
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '\\' | '@' | '-')
        });
    if ok {
        Ok(())
    } else {
        Err("The owner is not a user name.")
    }
}

/// The life of a token in days.
///
/// # Errors
/// The sentence of `token_store.py`.
pub fn check_days(days: i64) -> Result<(), String> {
    if (1..=MAX_DAYS).contains(&days) {
        Ok(())
    } else {
        Err(format!(
            "A token lives 1 to {MAX_DAYS} days (default {DEFAULT_DAYS}); there is no token without an expiry."
        ))
    }
}

/// A token never has more than the role of who asks (`cap`, a word; an unknown word ranks below viewer).
///
/// # Errors
/// The sentence of `token_store.py`.
pub fn check_cap(role: Role, cap: &str) -> Result<(), String> {
    match Role::parse(cap) {
        Some(have) if role <= have => Ok(()),
        _ => Err(format!(
            "A token cannot have more than your own role ({cap})."
        )),
    }
}

/// All checks of a new token in the order of `token_store.py` `check` (the name that is taken already is the store's check).
///
/// # Errors
/// The first sentence that applies.
pub fn check_request(
    name: &str,
    owner: &str,
    realm: &str,
    role: &str,
    days: i64,
    cap: Option<&str>,
) -> Result<Role, String> {
    check_name(name)?;
    let role = Role::parse(role).ok_or("The role is viewer, app-manager or admin.")?;
    if realm != "domain" && realm != "local" {
        return Err("The realm is domain or local.".to_owned());
    }
    check_owner(owner)?;
    check_days(days)?;
    if let Some(cap) = cap {
        check_cap(role, cap)?;
    }
    Ok(role)
}
