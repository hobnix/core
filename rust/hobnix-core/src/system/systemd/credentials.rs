//! The passwords of a job unit on their way to systemd (ADR 0038 JR16): each is staged in a file only root can read, systemd copies
//! it when the unit starts (`LoadCredential=`), and the file is removed right after, also when the start failed.

use super::unit::{UnitCredential, UnitName, staged_path};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How a staged file is removed: [`fs::remove_file`], or a fake in the tests.
type Remover = fn(&Path) -> io::Result<()>;

/// The staged files of one start. Dropping it removes every file, also after a panic.
pub(super) struct StagedCredentials {
    /// The name and the path of each file this start made, in order.
    files: Vec<(String, String)>,
    remover: Remover,
}

/// The names only: a path holds no secret, but the names are what a reader needs.
impl fmt::Debug for StagedCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.files.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("StagedCredentials")
            .field("names", &names)
            .finish_non_exhaustive()
    }
}

impl StagedCredentials {
    /// Makes `folder` (mode 0700, its parent as it is) and writes each password of `credentials` into `<folder>/<unit>.<name>`, a
    /// new file of mode 0600 from its first byte.
    ///
    /// # Errors
    /// `refused` when the folder cannot be made or a file cannot be written, also when it exists already: a file that was there is
    /// left as it is. The files made so far are removed; one that cannot be is named in the error, by its path.
    pub(super) fn stage(
        folder: &str,
        unit: &UnitName,
        credentials: &[UnitCredential<'_>],
    ) -> Result<StagedCredentials, SystemError> {
        StagedCredentials::stage_with(folder, unit, credentials, |path| fs::remove_file(path))
    }

    fn stage_with(
        folder: &str,
        unit: &UnitName,
        credentials: &[UnitCredential<'_>],
        remover: Remover,
    ) -> Result<StagedCredentials, SystemError> {
        let mut staged = StagedCredentials {
            files: Vec::new(),
            remover,
        };
        if credentials.is_empty() {
            return Ok(staged);
        }
        make_folder(Path::new(folder)).map_err(|error| {
            refused(
                unit,
                &format!("the password folder {folder} cannot be made"),
                error,
            )
        })?;
        for credential in credentials {
            let path = staged_path(folder, unit, credential.name);
            let unwritten = |error| {
                refused(
                    unit,
                    &format!("the password file {path} cannot be written"),
                    error,
                )
            };
            // a file that is there already is not ours: it is neither written nor removed
            let file = match create_private(Path::new(&path)) {
                Ok(file) => file,
                Err(error) => return Err(staged.fail(unwritten(error))),
            };
            staged
                .files
                .push((credential.name.to_string(), path.clone()));
            if let Err(error) = fill(file, credential.secret.expose().as_bytes()) {
                return Err(staged.fail(unwritten(error)));
            }
        }
        Ok(staged)
    }

    /// Removes the files made so far; `error`, naming each that is still there.
    fn fail(self, error: SystemError) -> SystemError {
        let leftover = self.remove();
        if leftover.is_empty() {
            error
        } else {
            error.with_leftover(&leftover)
        }
    }

    /// The name and the path of each file.
    pub(super) fn files(&self) -> Vec<(&str, String)> {
        self.files
            .iter()
            .map(|(name, path)| (name.as_str(), path.clone()))
            .collect()
    }

    /// Removes the files; returns those that are still there.
    pub(super) fn remove(mut self) -> Vec<PathBuf> {
        self.remove_all()
    }

    /// Removes each file and forgets it; returns those that are still there.
    fn remove_all(&mut self) -> Vec<PathBuf> {
        let remover = self.remover;
        std::mem::take(&mut self.files)
            .into_iter()
            .map(|(_, path)| PathBuf::from(path))
            .filter(|path| match remover(path) {
                Ok(()) => false,
                Err(error) => error.kind() != io::ErrorKind::NotFound,
            })
            .collect()
    }
}

impl Drop for StagedCredentials {
    fn drop(&mut self) {
        // Only after a panic: every other way out removes the files first and names those that stay. After a panic nobody is left
        // to name them.
        self.remove_all();
    }
}

/// The error of a staging step, `detail` naming a path only, never what was written.
fn refused(unit: &UnitName, detail: &str, error: io::Error) -> SystemError {
    SystemError::new(
        SystemName::Systemd,
        "start",
        unit.as_str(),
        SystemErrorKind::Refused,
    )
    .with_detail(detail)
    .because(error)
}

/// The folder with mode 0700, as `ilock_make_dirs` (lib/ilock.sh) makes its own: the parent, such as `/run/hs`, holds things that
/// others may read and keeps its mode. A folder that is something else, such as a link, is refused.
fn make_folder(folder: &Path) -> io::Result<()> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(folder) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        Ok(()) | Err(_) => {}
    }
    if !fs::symlink_metadata(folder)?.is_dir() {
        return Err(io::Error::other("not a folder"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A new file that only its owner can read or write, from its first byte. Fails when the name exists.
fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// All of `bytes`, then fsync.
fn fill(mut file: fs::File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.flush()?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Secret;
    use std::os::unix::fs::PermissionsExt;

    const JOB: &str = "20261203-120000-test-abcd";

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("metadata").permissions().mode() & 0o777
    }

    #[test]
    fn the_files_are_0600_in_a_0700_folder_and_gone_when_removed() {
        let temporary = crate::db::tests::TempDir::new("staged-credentials");
        let folder = temporary.0.join("hs").join("credentials");
        let folder = folder.to_str().expect("a UTF-8 path");
        let unit = UnitName::for_job(JOB).expect("a job id");
        let secret = Secret::new("hunter2");
        let credentials = [UnitCredential {
            name: "pw",
            secret: &secret,
        }];
        let staged = StagedCredentials::stage(folder, &unit, &credentials).expect("staged");
        let files = staged.files();
        let path = format!("{folder}/hs-job-{JOB}.pw");
        assert_eq!(files, [("pw", path.clone())]);
        assert_eq!(mode(Path::new(folder)), 0o700);
        assert_eq!(mode(Path::new(&path)), 0o600);
        assert_eq!(fs::read_to_string(&path).expect("the file"), "hunter2");
        assert_eq!(staged.remove(), Vec::<PathBuf>::new());
        assert!(!Path::new(&path).exists());
    }

    #[test]
    fn dropping_the_guard_removes_the_files() {
        let temporary = crate::db::tests::TempDir::new("staged-dropped");
        let folder = temporary.0.to_str().expect("a UTF-8 path");
        let unit = UnitName::for_job(JOB).expect("a job id");
        let secret = Secret::new("hunter2");
        let credentials = [UnitCredential {
            name: "pw",
            secret: &secret,
        }];
        let staged = StagedCredentials::stage(folder, &unit, &credentials).expect("staged");
        let path = format!("{folder}/hs-job-{JOB}.pw");
        assert!(Path::new(&path).exists());
        drop(staged);
        assert!(!Path::new(&path).exists());
    }

    #[test]
    fn an_error_part_way_removes_what_was_made_and_keeps_what_was_there() {
        let temporary = crate::db::tests::TempDir::new("staged-part-way");
        let folder = temporary.0.to_str().expect("a UTF-8 path");
        let unit = UnitName::for_job(JOB).expect("a job id");
        let there = format!("{folder}/hs-job-{JOB}.second");
        fs::write(&there, "old").expect("written");
        let secret = Secret::new("hunter2");
        let credentials = [
            UnitCredential {
                name: "first",
                secret: &secret,
            },
            UnitCredential {
                name: "second",
                secret: &secret,
            },
        ];
        let error = StagedCredentials::stage(folder, &unit, &credentials).expect_err("exists");
        assert_eq!(*error.kind(), SystemErrorKind::Refused);
        let text = error.to_string();
        assert!(text.contains(&there) && !text.contains("hunter2"), "{text}");
        assert!(!Path::new(&format!("{folder}/hs-job-{JOB}.first")).exists());
        assert_eq!(fs::read_to_string(&there).expect("the old file"), "old");
    }

    #[test]
    fn a_file_that_cannot_be_removed_after_an_error_part_way_is_named() {
        let temporary = crate::db::tests::TempDir::new("staged-not-removed");
        let folder = temporary.0.to_str().expect("a UTF-8 path");
        let unit = UnitName::for_job(JOB).expect("a job id");
        fs::write(format!("{folder}/hs-job-{JOB}.second"), "old").expect("written");
        let secret = Secret::new("hunter2");
        let credentials = [
            UnitCredential {
                name: "first",
                secret: &secret,
            },
            UnitCredential {
                name: "second",
                secret: &secret,
            },
        ];
        let stuck: Remover = |_| Err(io::Error::from(io::ErrorKind::PermissionDenied));
        let error =
            StagedCredentials::stage_with(folder, &unit, &credentials, stuck).expect_err("exists");
        let first = format!("{folder}/hs-job-{JOB}.first");
        let text = error.to_string();
        assert!(
            text.contains(&format!("{first} not removed")) && !text.contains("hunter2"),
            "{text}"
        );
        assert!(Path::new(&first).exists());
    }

    #[test]
    fn debug_shows_no_value() {
        let temporary = crate::db::tests::TempDir::new("staged-debug");
        let folder = temporary.0.to_str().expect("a UTF-8 path");
        let unit = UnitName::for_job(JOB).expect("a job id");
        let secret = Secret::new("hunter2");
        let credentials = [UnitCredential {
            name: "pw",
            secret: &secret,
        }];
        let staged = StagedCredentials::stage(folder, &unit, &credentials).expect("staged");
        let text = format!("{staged:?}");
        assert!(text.contains("pw") && !text.contains("hunter2"), "{text}");
    }
}
