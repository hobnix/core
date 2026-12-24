//! The checksum of an image as `iso-change.sh` reads it: 64 hexadecimal characters are a SHA-256, 128 a SHA-512, with an optional `sha256:` or
//! `sha512:` prefix that has to fit. Given in any case; kept in lower case.

use super::refusal::IsoRefusal;
use crate::Result;

/// The algorithm and the checksum, as the job gets them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Checksum {
    /// `sha256` or `sha512`.
    pub(super) algorithm: &'static str,
    /// The hexadecimal text without the prefix, in lower case.
    pub(super) want: String,
}

pub(super) fn parse(given: &str) -> Result<Checksum> {
    let lower = given.to_ascii_lowercase();
    let (prefix, hex) = if let Some(rest) = lower.strip_prefix("sha256:") {
        (Some("sha256"), rest)
    } else if let Some(rest) = lower.strip_prefix("sha512:") {
        (Some("sha512"), rest)
    } else {
        (None, lower.as_str())
    };
    if hex.is_empty()
        || !hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(IsoRefusal::ChecksumInvalid.refused("the checksum is hexadecimal text"));
    }
    let algorithm = match hex.len() {
        64 => "sha256",
        128 => "sha512",
        length => {
            return Err(IsoRefusal::ChecksumInvalid.refused(format!(
                "the checksum has {length} characters: SHA-256 has 64, SHA-512 has 128"
            )));
        }
    };
    if let Some(prefix) = prefix.filter(|prefix| *prefix != algorithm) {
        return Err(IsoRefusal::ChecksumInvalid.refused(format!(
            "the prefix {prefix} does not fit a checksum of {} characters",
            hex.len()
        )));
    }
    Ok(Checksum {
        algorithm,
        want: hex.to_string(),
    })
}
