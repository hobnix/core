//! Why a key is refused, with the code of scripts/lib/error-codes.tsv that the web interface shows it by. The texts are those of
//! scripts/ssh-key-change.sh.

use crate::Error;
use std::fmt;

/// The reasons the plan of a key change refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRefusal {
    /// More than 800 characters.
    TooLong,
    /// A line break or another control character in it.
    NotOneLine,
    /// Not the shape of a public key line.
    NotPublicKey,
    /// `ssh-keygen` does not accept it.
    KeyInvalid,
    /// Its key is in the list already.
    KeyListed,
    /// No key has this id.
    KeyUnknown,
    /// It is the last key.
    LastKey,
    /// It is the key of this SSH session.
    SessionKey,
    /// The write was refused when the job ran (the keys are read again there).
    Failed,
}

impl KeyRefusal {
    /// The code of the catalogue.
    pub fn code(self) -> &'static str {
        match self {
            KeyRefusal::TooLong => "ssh.too-long",
            KeyRefusal::NotOneLine => "ssh.not-one-line",
            KeyRefusal::NotPublicKey => "ssh.not-public-key",
            KeyRefusal::KeyInvalid => "ssh.key-invalid",
            KeyRefusal::KeyListed => "ssh.key-listed",
            KeyRefusal::KeyUnknown => "ssh.key-unknown",
            KeyRefusal::LastKey => "ssh.last-key",
            KeyRefusal::SessionKey => "ssh.session-key",
            KeyRefusal::Failed => "ssh.failed",
        }
    }

    /// The reason a person reads.
    pub fn reason(self) -> &'static str {
        match self {
            KeyRefusal::TooLong => "that is too long",
            KeyRefusal::NotOneLine => "it must be one line without control characters",
            KeyRefusal::NotPublicKey => {
                "that is not a public key line (ssh-ed25519 AAAA... comment): use the .pub file, never the private key"
            }
            KeyRefusal::KeyInvalid => "that is not a valid public key",
            KeyRefusal::KeyListed => "this key is in the list already",
            KeyRefusal::KeyUnknown => "there is no key with this id",
            KeyRefusal::LastKey => {
                "that is the last key: without a key nobody could log in over SSH again. Add the new one first."
            }
            KeyRefusal::SessionKey => {
                "that is the key your current SSH session used. Log in with another key first, then remove this one."
            }
            KeyRefusal::Failed => "the key could not be changed",
        }
    }

    /// The refusal as an error that carries `self` as its source, so a front end can read the code.
    pub fn refused(self) -> Error {
        Error::refused(self.reason()).because(self)
    }
}

impl fmt::Display for KeyRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for KeyRefusal {}
