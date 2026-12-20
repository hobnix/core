//! The file side of a change of `machine.toml` (`machine_set` and `machine-toml.py` `write_atomic`): the copy of the file before the change,
//! the new text written beside it and renamed over it with the mode and the owner of the old file, and the answers the services keep of
//! the old file dropped.

use super::edit::EditError;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Where the copy goes and where the services keep their answers.
#[derive(Debug)]
pub(super) struct Places {
    /// `machine.toml`.
    pub(super) file: PathBuf,
    /// The state folder: `machine.toml.before-<tag>` lives there.
    pub(super) state: PathBuf,
    /// `HS_MACHINE_CACHE`, None when it is not set or `off`.
    pub(super) cache: Option<PathBuf>,
}

fn error(places: &Places, action: &'static str, kind: SystemErrorKind) -> SystemError {
    SystemError::new(
        SystemName::Machine,
        action,
        places.file.display().to_string(),
        kind,
    )
}

/// The tag becomes part of a file name: letters, digits and `-` only.
fn is_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '-')
}

/// The text of the file as the tool reads it; the edit is `change`, which gives the new text or None for no change.
pub(super) fn change(
    places: &Places,
    tag: &str,
    edit: impl FnOnce(&str) -> Result<Option<String>, EditError>,
) -> Result<(), SystemError> {
    if !is_tag(tag) {
        return Err(error(places, "write", SystemErrorKind::Refused));
    }
    let old = fs::read(&places.file)
        .map_err(|cause| error(places, "read", SystemErrorKind::NotFound).because(cause))?;
    let text = String::from_utf8(old)
        .map_err(|cause| error(places, "read", SystemErrorKind::Unparsable).because(cause))?;
    let refused = |cause: EditError| error(places, "edit", SystemErrorKind::Refused).because(cause);
    let Some(edited) = edit(&text).map_err(refused)? else {
        return Ok(());
    };
    // the copy is of the file as it is now, and only when a state folder can be made (`_machine_backup`)
    let copy = fs::create_dir_all(&places.state)
        .ok()
        .map(|()| places.state.join(format!("machine.toml.before-{tag}")));
    write_over(places, &edited, copy.as_deref())?;
    drop_answers(places);
    Ok(())
}

/// A revert (`machine_restore`): `text`, which is what the file held before a change, goes back over it. No copy is made.
pub(super) fn put_back(places: &Places, text: &str) -> Result<(), SystemError> {
    write_over(places, text, None)?;
    drop_answers(places);
    Ok(())
}

/// `cp -p` of a text to `machine.toml.before-<tag>`: the mode of the file, which the answers of the services do not depend on.
pub(super) fn keep_copy(places: &Places, tag: &str, text: &str) -> Result<(), SystemError> {
    let refused =
        |cause: std::io::Error| error(places, "copy", SystemErrorKind::Refused).because(cause);
    if !is_tag(tag) {
        return Err(error(places, "copy", SystemErrorKind::Refused));
    }
    let mode = fs::metadata(&places.file).map_err(refused)?.mode() & 0o777;
    fs::create_dir_all(&places.state).map_err(refused)?;
    let copy = places.state.join(format!("machine.toml.before-{tag}"));
    fs::write(&copy, text)
        .and_then(|()| fs::set_permissions(&copy, fs::Permissions::from_mode(mode)))
        .map_err(refused)
}

fn write_over(places: &Places, text: &str, copy: Option<&Path>) -> Result<(), SystemError> {
    let refused =
        |cause: std::io::Error| error(places, "write", SystemErrorKind::Refused).because(cause);
    let meta = fs::metadata(&places.file).map_err(refused)?;
    if let Some(copy) = copy {
        fs::copy(&places.file, copy).map_err(refused)?;
    }
    let temporary = PathBuf::from(format!(
        "{}.tmp-{}",
        places.file.display(),
        std::process::id()
    ));
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| {
            fs::set_permissions(&temporary, fs::Permissions::from_mode(meta.mode() & 0o777))
        })
        .and_then(|()| {
            // a root run keeps the owner of the file; another user cannot, and the file stays its own
            std::os::unix::fs::chown(&temporary, Some(meta.uid()), Some(meta.gid()))
                .unwrap_or_default();
            fs::rename(&temporary, &places.file)
        });
    written.map_err(|cause| {
        fs::remove_file(&temporary).unwrap_or_default();
        refused(cause)
    })
}

/// `_machine_cache_clear`: every answer the services kept of the old file.
fn drop_answers(places: &Places) {
    let Some(cache) = &places.cache else {
        return;
    };
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
        if !is_hidden && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            fs::remove_file(entry.path()).unwrap_or_default();
        }
    }
}
