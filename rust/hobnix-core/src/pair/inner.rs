//! What is inside the box, and the checks of its names.

use crate::Secret;
use serde_json::{Value, json};

/// What the other side gets (or hands over) inside the box. Debug is safe: the password is a [`Secret`].
#[derive(Debug)]
pub struct Inner {
    /// The name of the server that gives the share.
    pub server: String,
    /// The address it is reached at, such as `alpha.local`.
    pub host: String,
    /// The share to mount.
    pub share: String,
    /// The user made for the other side, with read access to the share.
    pub login: String,
    /// The short name of the user's domain; may be empty.
    pub domain: String,
    /// The password of that user.
    pub password: Secret,
    /// The public SSH host key of the giving server, as its key line; may be empty.
    pub hostkey: String,
}

impl Inner {
    /// The JSON that goes into the box. It holds the password in the clear: seal it, never print or log it.
    pub fn to_json(&self) -> Value {
        json!({"server": self.server, "host": self.host, "share": self.share, "login": self.login,
               "domain": self.domain, "password": self.password.expose(), "hostkey": self.hostkey})
    }

    /// Read what came out of a box, which the other side wrote: None unless every name passes its check and there is a password of at
    /// most 256 bytes. A missing `hostkey` reads as empty.
    pub fn from_json(json: &Value) -> Option<Inner> {
        let field = |key: &str| json.get(key).and_then(Value::as_str).map(str::to_string);
        Some(Inner {
            server: field("server").filter(|x| valid_name(x))?,
            host: field("host").filter(|x| valid_host(x))?,
            share: field("share").filter(|x| valid_share(x))?,
            login: field("login").filter(|x| valid_login(x))?,
            domain: field("domain").filter(|x| x.is_empty() || valid_login(x))?,
            password: Secret::new(field("password").filter(|x| !x.is_empty() && x.len() <= 256)?),
            hostkey: field("hostkey").unwrap_or_default(),
        })
    }
}

fn word_ok(text: &str, max: usize, extra: &str) -> bool {
    let mut it = text.chars();
    text.len() <= max
        && it.next().is_some_and(|first| first.is_ascii_alphanumeric())
        && it.all(|ch| ch.is_ascii_alphanumeric() || extra.contains(ch))
}

/// The host name of a server: lower case, digits and dashes, at most 20 (`^[a-z0-9][a-z0-9-]{0,19}$`).
pub fn valid_name(text: &str) -> bool {
    word_ok(text, 20, "-") && !text.chars().any(|ch| ch.is_ascii_uppercase())
}
/// A share name: at most 64 ASCII letters, digits, `.`, `_` and `-`, the first a letter or digit, so no option and no path.
pub fn valid_share(text: &str) -> bool {
    word_ok(text, 64, "._-")
}
/// A user or domain name, by the same rule as a share name.
pub fn valid_login(text: &str) -> bool {
    word_ok(text, 64, "._-")
}
/// A host to connect to, perhaps with a port: at most 253 ASCII letters, digits, `.`, `_`, `:` and `-`, the first a letter or digit.
pub fn valid_host(text: &str) -> bool {
    word_ok(text, 253, "._:-")
}
