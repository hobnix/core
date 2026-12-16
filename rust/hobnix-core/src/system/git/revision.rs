//! The name of a revision that Git is asked about.

use std::fmt;

/// A name of a revision (a branch, a tag, a hash) that cannot be taken for an option or for a range, and holds no character that Git
/// reads as more than a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    /// None for a name that starts with `-`, is empty, holds a control character, white space or one of `~^:?*[\`, or has `..` or `@{` in
    /// it, or is `@`: what Git itself refuses in the name of a ref, and the starts of an option and of a range.
    pub fn parse(name: &str) -> Option<Revision> {
        let is_plain = !name.is_empty()
            && !name.starts_with('-')
            && name != "@"
            && !name.contains("..")
            && !name.contains("@{")
            && !name.chars().any(|character| {
                character.is_control()
                    || character.is_whitespace()
                    || "~^:?*[\\".contains(character)
            });
        is_plain.then(|| Revision(name.to_string()))
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
