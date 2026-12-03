//! The passwords of a job inside its unit (ADR 0038 JR16, JR17): systemd copied them into `$CREDENTIALS_DIRECTORY`; each is read
//! from there when `apply` asks for it, into a [`Secret`], and nothing else keeps it.

use crate::ops::CredentialName;
use crate::{Error, Result, Secret};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The longest password a file may hold, in bytes.
const PASSWORD_LIMIT: u64 = 4096;

/// The passwords one job may read: those its change declares, from the folder systemd made for its unit.
pub struct Credentials {
    folder: Option<PathBuf>,
    declared: &'static [CredentialName],
}

/// The names only.
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.declared.iter().map(|name| name.as_str()).collect();
        f.debug_struct("Credentials")
            .field("declared", &names)
            .finish_non_exhaustive()
    }
}

impl Credentials {
    /// The passwords `declared` by a change, in `folder` (`$CREDENTIALS_DIRECTORY`; None when systemd gave the unit none).
    pub fn from_directory(
        folder: Option<&Path>,
        declared: &'static [CredentialName],
    ) -> Credentials {
        Credentials {
            folder: folder.map(Path::to_path_buf),
            declared,
        }
    }

    /// No password at all: for a change that declares none.
    pub fn none() -> Credentials {
        Credentials::from_directory(None, &[])
    }

    /// Reads the password `name` from its file, again on each call.
    ///
    /// # Errors
    ///
    /// `Refused` for a name that was not declared; `Failed` when it is not there (JR17: the server restarted, say), is longer than
    /// 4 KiB, is not text or cannot be read. The error names the password, never its content.
    pub fn get(&self, name: CredentialName) -> Result<Secret> {
        if !self.declared.contains(&name) || !name.is_valid() {
            return Err(Error::refused(format!(
                "the change did not declare the password {name}"
            )));
        }
        let gone = || {
            Error::failed(format!(
                "{name}: the password is gone (the server restarted?); start it again"
            ))
        };
        let Some(folder) = &self.folder else {
            return Err(gone());
        };
        let file = match fs::File::open(folder.join(name.as_str())) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(gone()),
            Err(error) => return Err(unreadable(name).because(error)),
        };
        let mut bytes = Vec::new();
        file.take(PASSWORD_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| unreadable(name).because(error))?;
        if bytes.len() > usize::try_from(PASSWORD_LIMIT).unwrap_or(usize::MAX) {
            return Err(Error::failed(format!("{name}: the password is too long")));
        }
        match String::from_utf8(bytes) {
            Ok(text) => Ok(Secret::new(text)),
            // the error of the conversion holds the bytes: it is not kept
            Err(_) => Err(Error::failed(format!("{name}: the password is not text"))),
        }
    }
}

fn unreadable(name: CredentialName) -> Error {
    Error::failed(format!("{name}: the password cannot be read"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    const PASSWORD: CredentialName = CredentialName("pw");
    const DECLARED: &[CredentialName] = &[PASSWORD];

    #[test]
    fn a_declared_password_is_read_on_each_call() {
        let folder = TempDir::new("runner-credentials");
        fs::write(folder.0.join("pw"), "hunter2").expect("written");
        let credentials = Credentials::from_directory(Some(&folder.0), DECLARED);
        assert_eq!(
            credentials.get(PASSWORD).expect("there").expose(),
            "hunter2"
        );
        fs::write(folder.0.join("pw"), "other").expect("written");
        assert_eq!(credentials.get(PASSWORD).expect("there").expose(), "other");
    }

    #[test]
    fn an_undeclared_name_is_refused() {
        let folder = TempDir::new("runner-credentials-undeclared");
        fs::write(folder.0.join("other"), "hunter2").expect("written");
        let credentials = Credentials::from_directory(Some(&folder.0), DECLARED);
        let error = credentials
            .get(CredentialName("other"))
            .expect_err("not declared");
        assert!(matches!(error, Error::Refused(_)), "{error:?}");
        assert_eq!(
            error.message(),
            "the change did not declare the password other"
        );
    }

    #[test]
    fn a_missing_password_is_gone() {
        let folder = TempDir::new("runner-credentials-gone");
        let text = "pw: the password is gone (the server restarted?); start it again";
        for credentials in [
            Credentials::from_directory(None, DECLARED),
            Credentials::from_directory(Some(&folder.0), DECLARED),
        ] {
            let error = credentials.get(PASSWORD).expect_err("gone");
            assert!(matches!(error, Error::Failed(_)), "{error:?}");
            assert_eq!(error.message(), text);
        }
    }

    #[test]
    fn a_long_or_binary_password_is_refused_without_its_content() {
        let folder = TempDir::new("runner-credentials-long");
        let credentials = Credentials::from_directory(Some(&folder.0), DECLARED);
        fs::write(folder.0.join("pw"), "a".repeat(4096)).expect("written");
        assert_eq!(
            credentials.get(PASSWORD).expect("4 KiB").expose().len(),
            4096
        );
        fs::write(folder.0.join("pw"), "a".repeat(4097)).expect("written");
        let long = credentials.get(PASSWORD).expect_err("too long");
        assert_eq!(long.message(), "pw: the password is too long");
        fs::write(folder.0.join("pw"), b"hunter\xff").expect("written");
        let binary = credentials.get(PASSWORD).expect_err("not text");
        assert_eq!(binary.message(), "pw: the password is not text");
        assert!(!format!("{binary:?}").contains("hunter"));
    }

    #[test]
    fn debug_shows_no_value() {
        let folder = TempDir::new("runner-credentials-debug");
        fs::write(folder.0.join("pw"), "hunter2").expect("written");
        let credentials = Credentials::from_directory(Some(&folder.0), DECLARED);
        let text = format!("{credentials:?}");
        assert!(text.contains("pw") && !text.contains("hunter2"), "{text}");
    }
}
