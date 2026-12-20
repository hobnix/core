//! The share folders of the pools and the line files of the state folder.

use super::{ReadSettings, ShareFolder, ShareKind, Switch};
use crate::{Error, Result};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

/// A list longer than this is refused: no list of a home server comes near it.
pub(super) const FILE_LIMIT: u64 = 4 << 20;

/// What `read_limited` makes of a file: its bytes, or nothing when it is not there or cannot be read (Bash sends the error to
/// `/dev/null`). Over the limit is an error.
pub(super) fn read_limited(path: &Path) -> Result<Option<Vec<u8>>> {
    let Ok(file) = fs::File::open(path) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    if file.take(FILE_LIMIT + 1).read_to_end(&mut bytes).is_err() {
        return Ok(None);
    }
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(Error::failed(format!(
            "{} is longer than {FILE_LIMIT} bytes",
            path.display()
        )));
    }
    Ok(Some(bytes))
}

/// `grep -qxF`: whether a whole line of `content`, split at `\n` only, is `name`.
fn has_line(content: &[u8], name: &str) -> bool {
    content
        .split(|byte| *byte == b'\n')
        .any(|line| line == name.as_bytes())
}

/// Whether a share is switched off, with the lists read once.
pub(super) struct OffRule {
    /// `backup-on`, read only when new shares are off.
    on: Option<Vec<u8>>,
    /// `backup-off`, read only when it decides.
    off: Option<Vec<u8>>,
}

impl OffRule {
    /// Reads the list that decides: with new shares off and a `backup-on`, that one; else `backup-off`.
    pub(super) fn load(settings: &ReadSettings) -> Result<OffRule> {
        let state = &settings.state_dir;
        let on = match settings.new_shares {
            super::NewShares::Off => read_limited(&state.join("backup-on"))?,
            super::NewShares::On => None,
        };
        let off = if on.is_some() {
            None
        } else {
            read_limited(&state.join("backup-off"))?
        };
        Ok(OffRule { on, off })
    }

    pub(super) fn switch(&self, name: &str) -> Switch {
        let is_off = match (&self.on, &self.off) {
            (Some(on), _) => !has_line(on, name),
            (None, Some(off)) => has_line(off, name),
            (None, None) => false,
        };
        if is_off { Switch::Off } else { Switch::On }
    }
}

/// Whether the share `name` is left out of the backup, as `is_off` of backup.sh says once `migrate_on` has run.
///
/// # Errors
/// Failed when a list is over its size limit.
pub fn is_off(settings: &ReadSettings, name: &str) -> Result<bool> {
    Ok(OffRule::load(settings)?.switch(name) == Switch::Off)
}

/// The instances in the backup, in the order of `backup-instances`: names trimmed, empty lines left out, a last line without a line
/// end dropped (`read` of Bash gives false for it).
///
/// # Errors
/// Failed when the list is over its size limit.
pub fn instances(settings: &ReadSettings) -> Result<Vec<String>> {
    let Some(content) = read_limited(&settings.state_dir.join("backup-instances"))? else {
        return Ok(Vec::new());
    };
    let mut lines: Vec<&[u8]> = content.split(|byte| *byte == b'\n').collect();
    // what follows the last line end is not a whole line
    lines.pop();
    Ok(lines
        .into_iter()
        .map(trim_blanks)
        .filter(|line| !line.is_empty())
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect())
}

/// The bytes without the spaces and tabs at both ends.
fn trim_blanks(line: &[u8]) -> &[u8] {
    let is_blank = |byte: &u8| *byte == b' ' || *byte == b'\t';
    let start = line.iter().position(|byte| !is_blank(byte));
    let end = line.iter().rposition(|byte| !is_blank(byte));
    match (start, end) {
        (Some(first), Some(last)) => line.get(first..=last).unwrap_or_default(),
        _ => &[],
    }
}

/// The share folders of every root: `<root>/shares` then `<root>/sensitive`, each sorted by the bytes of the line `find | sort -k2`
/// sorts (the name, a space, the path). A folder that cannot be read gives nothing; a name Bash would split in the middle is left out.
pub fn share_folders(settings: &ReadSettings) -> Vec<ShareFolder> {
    let mut folders = Vec::new();
    for root in &settings.roots {
        for kind in [ShareKind::Shares, ShareKind::Sensitive] {
            folders.extend(folders_in(root, kind));
        }
    }
    folders
}

/// The folders of one kind under one root.
fn folders_in(root: &Path, kind: ShareKind) -> Vec<ShareFolder> {
    let mut parent = root.as_os_str().to_os_string();
    parent.push("/");
    parent.push(kind.word());
    let parent = PathBuf::from(parent);
    if !fs::metadata(&parent).is_ok_and(|meta| meta.is_dir()) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&parent) else {
        return Vec::new();
    };
    let mut found: Vec<(Vec<u8>, ShareFolder)> = entries
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|file_type| file_type.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let is_splittable = name.contains([' ', '\t', '\n']);
            if name.is_empty() || name == "lost+found" || is_splittable {
                return None;
            }
            let mut path = parent.as_os_str().to_os_string().into_vec();
            path.push(b'/');
            path.extend_from_slice(name.as_bytes());
            let mut key = name.clone().into_bytes();
            key.push(b' ');
            key.extend_from_slice(&path);
            let path = PathBuf::from(OsString::from_vec(path));
            Some((key, ShareFolder { kind, name, path }))
        })
        .collect();
    found.sort_by(|left, right| left.0.cmp(&right.0));
    found.into_iter().map(|(_, folder)| folder).collect()
}
