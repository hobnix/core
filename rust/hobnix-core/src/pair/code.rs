//! The code a person reads out on one server and types on the other.

use super::Random;
use crate::{Error, Result};

/// The alphabet of the setup code (`scripts/first_run.py)`: no 0 O 1 I. 32 letters, so one random byte masked with 31 is uniform.
pub const ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// The letters of a code, not counting the dashes between its groups.
pub const CODE_LEN: usize = 16;

/// A new code, written as four groups of four.
///
/// # Errors
/// What `rng` returns when it has no random bytes.
pub fn new_code(rng: &mut dyn Random) -> Result<String> {
    let mut random = [0u8; CODE_LEN];
    rng.fill(&mut random)?;
    let mut code = String::with_capacity(CODE_LEN + 3);
    for (position, byte) in random.iter().enumerate() {
        if position > 0 && position % 4 == 0 {
            code.push('-');
        }
        let letter = ALPHABET
            .as_bytes()
            .get(usize::from(byte & 31))
            .ok_or_else(|| Error::failed("the new code is not valid"))?;
        code.push(char::from(*letter));
    }
    Ok(code)
}

/// What a person types: any case, with or without dashes and spaces. None when it cannot be a code.
pub fn normalize(text: &str) -> Option<String> {
    if text.len() > 64 {
        return None;
    }
    let code: String = text
        .chars()
        .filter(|ch| !matches!(ch, '-' | ' ' | '\t'))
        .flat_map(char::to_uppercase)
        .collect();
    (code.len() == CODE_LEN && code.chars().all(|ch| ALPHABET.contains(ch))).then_some(code)
}

/// The normalized code written as four groups of four.
pub fn format_code(norm: &str) -> String {
    norm.as_bytes()
        .chunks(4)
        .map(|group| std::str::from_utf8(group).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("-")
}
