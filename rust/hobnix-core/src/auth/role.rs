//! The three roles (ADR 0012 decision 1): `viewer < app-manager < admin`. The type is the one of the operations (`ops::Role`); here it
//! gets its words on the wire and the rules of a session's role.

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

pub use crate::ops::Role;

impl Role {
    /// The role of a word, `None` for any other text.
    pub fn parse(word: &str) -> Option<Role> {
        match word {
            "viewer" => Some(Role::Viewer),
            "app-manager" => Some(Role::AppManager),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }

    /// The role of a session as web-serve.py `_role`: a session written before roles existed has none and is an admin (only admins could
    /// sign in then); any other value that is not a role is a viewer.
    pub fn from_session(value: Option<&str>) -> Role {
        value.map_or(Role::Admin, |word| {
            Role::parse(word).unwrap_or(Role::Viewer)
        })
    }
}

/// True when the role `have` may do what `need` asks: each role includes the ones before it.
pub fn role_ok(have: Role, need: Role) -> bool {
    have >= need
}

impl Serialize for Role {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.word())
    }
}

impl<'de> Deserialize<'de> for Role {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = String::deserialize(deserializer)?;
        Role::parse(&word)
            .ok_or_else(|| de::Error::custom("the role is viewer, app-manager or admin"))
    }
}
