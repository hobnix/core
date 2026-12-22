//! The API tokens as the plan of a change asks about them (scripts/token-change.sh): whether a token could be made, and whose a token is.
//! The store (`api-tokens.json`, its lock, the hashes) is [`crate::auth::TokenStore`]; nothing is written here.

use crate::auth::token_store::{NewToken, TokenStore};
use std::fmt;
use std::path::PathBuf;

use super::config::Config;

/// The tokens of this server.
pub trait Tokens: fmt::Debug + Send + Sync {
    /// Read. Why a token with these values could not be made, in the sentence of the store; None when it could.
    fn problem(&self, request: &TokenRequest<'_>) -> Option<String>;

    /// Read. The owner of the token called `name`; None when there is none.
    fn owner_of(&self, name: &str) -> Option<String>;
}

/// What a new token is asked for: [`NewToken`] with the days as the store takes them.
#[derive(Debug, Clone, Copy)]
pub struct TokenRequest<'a> {
    /// The name its owner gives it.
    pub name: &'a str,
    /// The person it belongs to.
    pub owner: &'a str,
    /// `domain` or `local`.
    pub realm: &'a str,
    /// The role word.
    pub role: &'a str,
    /// How many days it lives.
    pub days: i64,
    /// The role of whoever asks.
    pub cap: Option<&'a str>,
}

/// The [`Tokens`] of this machine.
#[derive(Debug)]
pub(crate) struct TokenFile {
    store: TokenStore,
}

impl TokenFile {
    pub(crate) fn new(config: &Config) -> TokenFile {
        let file: PathBuf = config.token_file_path();
        TokenFile {
            store: TokenStore::new(file),
        }
    }
}

impl Tokens for TokenFile {
    fn problem(&self, request: &TokenRequest<'_>) -> Option<String> {
        let asked = NewToken {
            name: request.name,
            owner: request.owner,
            realm: request.realm,
            role: request.role,
            days: request.days,
            cap: request.cap,
        };
        self.store
            .check(&asked)
            .err()
            .map(|error| error.message().to_string())
    }

    fn owner_of(&self, name: &str) -> Option<String> {
        self.store.by_name(name).map(|row| row.owner)
    }
}
