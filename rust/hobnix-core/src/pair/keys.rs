//! The values both sides derive from a code, and the box sealed with them (docs/PLAN-remote-shares.md D4).

use super::Random;
use super::encoding::{b64, hex, unb64, unhex};
use crate::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use serde_json::{Value, json};
use sha2::Sha256;

/// The two values both sides derive from the code (HKDF-SHA256, empty salt): the id is sent, the key never.
pub struct Keys {
    /// The public name of a code, in hex: what is sent and looked up in place of the code.
    pub id: String,
    pub(super) key: [u8; 32],
}

/// The id only: the key is never printed.
impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys")
            .field("id", &self.id)
            .field("key", &"***")
            .finish()
    }
}

/// What HKDF or the cipher said: without their `std` feature their errors are not [`std::error::Error`]. Both are unit structs, so a
/// cause of this type can hold neither the code, nor a key, nor a text to be sealed.
#[derive(Debug)]
enum KeyError {
    Derive(hkdf::InvalidLength),
    Seal(chacha20poly1305::aead::Error),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::Derive(error) => std::fmt::Display::fmt(error, f),
            KeyError::Seal(error) => std::fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for KeyError {}

/// 32 bytes of HKDF-SHA256 over the code. HKDF refuses only an output above 8160 bytes.
fn expand(norm: &str, info: &str) -> Result<[u8; 32]> {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(None, norm.as_bytes())
        .expand(info.as_bytes(), &mut out)
        .map_err(|error| {
            Error::failed("cannot derive the keys of the code").because(KeyError::Derive(error))
        })?;
    Ok(out)
}

/// The id and the key of a normalized code.
///
/// # Errors
/// `Failed` when HKDF gives no output. It refuses only an output far longer than the 32 bytes asked for here, so this does not happen.
pub fn derive(norm: &str) -> Result<Keys> {
    Ok(Keys {
        id: hex(&expand(norm, "hobnix remote v1 id")?),
        key: expand(norm, "hobnix remote v1 key")?,
    })
}

impl Keys {
    pub(super) fn from_stored(id: &str, key_hex: &str) -> Option<Keys> {
        let key_bytes = unhex(key_hex)?;
        Some(Keys {
            id: id.to_string(),
            key: key_bytes.try_into().ok()?,
        })
    }
}

/// ChaCha20-Poly1305 with the derived key; `aad` is authenticated, not sent inside.
///
/// # Errors
/// `Failed` when the cipher refuses the input: only a text far longer than anything a pairing seals.
pub fn seal(keys: &Keys, nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(&keys.key))
        .encrypt(Nonce::from_slice(nonce), Payload { msg: plain, aad })
        .map_err(|error| Error::failed("cannot seal").because(KeyError::Seal(error)))
}

/// Open a box of [`seal`]: None when the nonce is not 12 bytes, or the box was not made with this key, nonce and `aad`, or was changed.
pub fn open(keys: &Keys, nonce: &[u8], aad: &[u8], boxed: &[u8]) -> Option<Vec<u8>> {
    if nonce.len() != 12 {
        return None;
    }
    ChaCha20Poly1305::new(Key::from_slice(&keys.key))
        .decrypt(Nonce::from_slice(nonce), Payload { msg: boxed, aad })
        .ok()
}

/// `{"v":1,"nonce":..,"box":..}`; `aad` is the request body of the claim (or the id of a push).
///
/// # Errors
/// What `rng` returns when it has no bytes for the nonce, and the errors of [`seal`].
pub fn seal_answer(keys: &Keys, rng: &mut dyn Random, aad: &[u8], inner: &[u8]) -> Result<Value> {
    let mut nonce = [0u8; 12];
    rng.fill(&mut nonce)?;
    let boxed = seal(keys, &nonce, aad, inner)?;
    Ok(json!({"v": 1, "nonce": b64(&nonce), "box": b64(&boxed)}))
}

/// Open the JSON of [`seal_answer`]: None for another version, a missing or garbled field, or a box that does not open.
pub fn open_answer(keys: &Keys, aad: &[u8], answer: &Value) -> Option<Vec<u8>> {
    if answer.get("v")? != 1 {
        return None;
    }
    let nonce = unb64(answer.get("nonce")?.as_str()?)?;
    let boxed = unb64(answer.get("box")?.as_str()?)?;
    open(keys, &nonce, aad, &boxed)
}
