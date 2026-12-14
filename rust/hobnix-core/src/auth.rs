//! Sign-in, sessions, roles and API tokens as plain data and pure logic (#1430 step 1, ADR 0012, ADR 0037 rules 3, 4, 9, 12, 13).
//! The port of the sign-in parts of `scripts/web-serve.py`, `scripts/token_store.py` and `scripts/first_run.py`: the same bytes for the same
//! inputs (tests/fixtures/web-signin/vectors.json). No clock and no random source here: callers pass them in. The one file is the token
//! file of [`token_store`] (#1430 step 2).

pub mod actor;
pub mod first_run;
pub mod owner_role;
pub mod role;
pub mod role_table;
pub mod session;
pub mod throttle;
pub mod token;
pub mod token_store;

#[cfg(test)]
mod tests;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub use actor::{Actor, actor_name};
pub use owner_role::{OwnerRoleCache, Resolver, Verdict};
pub use role::{Role, role_ok};
pub use role_table::{RoleTable, TOKEN_CHANGE_ALLOWED, TOKEN_CHANGE_DENIED, TOKEN_DENIED};
pub use session::{SessionRecord, SessionToken, csrf_for, csrf_ok, session_hash, sid};
pub use throttle::{Throttle, TokenLimiter};
pub use token::{ApiToken, TokenRecord, token_hash, token_id};
pub use token_store::{Created, NewToken, TokenStore, list_line};

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding, as Python's `urlsafe_b64encode(b).rstrip("=")`.
pub fn base64url(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 4];
        for (slot, byte) in group.iter_mut().skip(1).zip(chunk) {
            *slot = *byte;
        }
        let bits = u32::from_be_bytes(group);
        // n bytes give n + 1 letters; six bits are always inside the 64 letters
        let letters = [18u32, 12, 6, 0].into_iter().take(chunk.len() + 1);
        text.extend(letters.filter_map(|shift| {
            let [.., low] = (bits >> shift).to_be_bytes();
            B64URL
                .get(usize::from(low & 63))
                .map(|&letter| char::from(letter))
        }));
    }
    text
}

/// Lower-case hex of bytes.
pub fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        for half in [byte >> 4, byte & 0x0f] {
            text.extend(char::from_digit(u32::from(half), 16));
        }
    }
    text
}

/// sha256 of a text, lower-case hex (Python `hashlib.sha256(s.encode()).hexdigest()`).
pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/// Equal texts, compared in constant time for equal lengths (Python `secrets.compare_digest`).
pub fn same_secret(left: &str, right: &str) -> bool {
    left.as_bytes().ct_eq(right.as_bytes()).into()
}
