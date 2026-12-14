//! Who a command runs for: the `HS_ACTOR` of the audit line (web-serve.py `actor_name`).

/// The audit form of a name: every character but `A-Za-z0-9._@-` becomes `_`, at most 64 characters.
pub fn actor_name(user: &str) -> String {
    user.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '@' | '-') {
                character
            } else {
                '_'
            }
        })
        .take(64)
        .collect()
}

/// The person or token a request runs for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    /// A signed-in person.
    Person(String),
    /// A bearer token of `owner` with the id `id`.
    Token {
        /// The owner of the token.
        owner: String,
        /// The id of the token (never the token).
        id: String,
    },
}

impl Actor {
    /// The `HS_ACTOR` value: the person, or `<owner> via token <id>`, in the audit form.
    pub fn audit_name(&self) -> String {
        match self {
            Actor::Person(name) => actor_name(name),
            Actor::Token { owner, id } => actor_name(&format!("{owner} via token {id}")),
        }
    }
}
