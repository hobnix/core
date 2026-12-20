//! `ssh-key list`: the keys that may log in, one line each. The `hs sys ssh-key list` lines are those of `--list` in
//! scripts/ssh-key.sh, byte for byte (tests/ssh-key-list-rust.sh compares them): id, type, comment, session.

use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, SystemErrorKind};
use crate::{Error, Result};

/// The operation `ssh-key list`.
pub(crate) struct SshKeyList;

impl Read for SshKeyList {
    type Input = NoInput;
    type Output = SshKeyRows;

    const DECLARATION: Declaration = Declaration {
        name: "ssh-key list",
        summary: "The SSH keys that may log in, never the key itself",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    /// None: the file of the machine is not one of the resources the locks and the signals know. Its resource comes with the first
    /// change that names it.
    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<SshKeyRows> {
        rows(host)
    }
}

/// The keys of `machine.toml` as rows, in the order of the file.
///
/// # Errors
/// `Refused` for a machine without `machine.toml` or without the list; what the system reports otherwise.
pub(super) fn rows(host: &Host) -> Result<SshKeyRows> {
    let machine = host.machine();
    let listed = match machine.ssh_keys() {
        Err(error) if matches!(error.kind(), SystemErrorKind::NotFound) => {
            return Err(Error::refused(format!("No {}.", machine.file_path())));
        }
        found => found?,
    };
    let keys = listed.ok_or_else(|| no_list(host))?;
    let session = machine.session_fingerprint()?.unwrap_or_default();
    let mut found = Vec::new();
    for key in keys.iter().filter(|key| !key.is_empty()) {
        let comment = comment_of(key);
        let fingerprint = machine.fingerprint(key)?;
        let id = fingerprint.unwrap_or_else(|| comment.clone());
        let is_session = !session.is_empty() && id == session;
        found.push(SshKeyRow {
            id,
            kind: kind_of(key),
            comment,
            is_session,
        });
    }
    Ok(SshKeyRows(found))
}

/// The refusal of a machine file without the list, with the words of scripts/ssh-key.sh.
pub(super) fn no_list(host: &Host) -> Error {
    Error::refused(format!(
        "There is no sshKeys list in {}.",
        host.machine().file_path()
    ))
}

/// One key.
pub(super) struct SshKeyRow {
    /// The fingerprint, or the comment when there is none.
    pub(super) id: String,
    /// `ed25519`, `rsa`, `ecdsa-nistp256` and so on.
    pub(super) kind: String,
    /// What follows the key; `-` when there is none.
    pub(super) comment: String,
    /// Whether this SSH session logged in with it.
    pub(super) is_session: bool,
}

/// The keys, in the order of the file.
pub(crate) struct SshKeyRows(pub(super) Vec<SshKeyRow>);

impl SysLines for SshKeyRows {
    fn sys_lines(&self) -> String {
        let mut lines = String::new();
        for row in &self.0 {
            let session = if row.is_session { "yes" } else { "no" };
            let columns = [&row.id, &row.kind, &row.comment, session];
            lines.push_str(&columns.join("\t"));
            lines.push('\n');
        }
        lines
    }
}

/// What follows the second space, as `cut -d' ' -f3-` takes it (a line without a space is its own comment, as `cut` prints it);
/// `-` when that is empty.
pub(super) fn comment_of(key: &str) -> String {
    let comment = if key.contains(' ') {
        key.splitn(3, ' ').nth(2).unwrap_or_default()
    } else {
        key
    };
    if comment.is_empty() { "-" } else { comment }.to_string()
}

/// The comment as ssh-key.sh names it when it looks for a key: `(no comment)` when there is none.
pub(super) fn comment_for_match(key: &str) -> String {
    let comment = if key.contains(' ') {
        key.splitn(3, ' ').nth(2).unwrap_or_default()
    } else {
        key
    };
    if comment.is_empty() {
        "(no comment)"
    } else {
        comment
    }
    .to_string()
}

/// The second word, as `cut -d' ' -f2` takes it: the whole line when it has no space.
pub(super) fn body_of(key: &str) -> &str {
    key.split(' ').nth(1).unwrap_or(key)
}

/// The first word.
pub(super) fn type_word(key: &str) -> &str {
    key.split(' ').next().unwrap_or_default()
}

/// The first word without `ssh-`, and `ecdsa-sha2-` written `ecdsa-`.
pub(super) fn kind_of(key: &str) -> String {
    let word = key.split(' ').next().unwrap_or_default();
    let word = word.strip_prefix("ssh-").unwrap_or(word);
    match word.strip_prefix("ecdsa-sha2-") {
        Some(rest) => format!("ecdsa-{rest}"),
        None => word.to_string(),
    }
}
