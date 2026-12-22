//! What a send leaves next to the channel files, byte for byte as `_chan_upsert` of scripts/lib/channels.sh does it: `.results` (the last send of
//! each channel: time, `ok` or `failed`, a short reason) and `.told` (which channels took the last message about a problem). A write that fails
//! is ignored: a send never fails because of its bookkeeping.

use super::ChannelFiles;
use crate::system::process::reduced;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Replaces the row of `key` in `file` (its first tab separated field) or adds it as the last row; the folder is `0700`, the file `0600`.
fn upsert(folder: &Path, file_name: &str, key: &str, rest: &str) {
    let built = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .is_ok();
    if built {
        // `chmod 700` of the script: a failure is not looked at
        drop(fs::set_permissions(
            folder,
            fs::Permissions::from_mode(0o700),
        ));
    } else {
        return;
    }
    let file = folder.join(file_name);
    let mut text = String::new();
    if let Ok(bytes) = fs::read(&file) {
        let old = String::from_utf8_lossy(&bytes);
        // `awk` reads the last line without its newline and writes it with one
        let mut rows: Vec<&str> = old.split('\n').collect();
        if old.ends_with('\n') || old.is_empty() {
            rows.pop();
        }
        for row in rows {
            if row.split('\t').next().unwrap_or_default() != key {
                text.push_str(row);
                text.push('\n');
            }
        }
    }
    text.push_str(&[key, "\t", rest, "\n"].concat());
    let staged = folder.join([file_name, ".new"].concat());
    let written = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&staged)
        .and_then(|mut handle| handle.write_all(text.as_bytes()))
        .is_ok();
    if !(written && fs::rename(&staged, &file).is_ok()) {
        // best effort: nothing is left half written
        drop(fs::remove_file(&staged));
    }
}

impl ChannelFiles {
    /// `${HS_NOW:-$(date +%s)}`.
    fn stamp(&self) -> String {
        self.now_knob.clone().unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
                .to_string()
        })
    }

    /// `chan_result_set <name> ok|failed [reason]`.
    pub(super) fn set_result(&self, name: &str, state: &str, reason: &str) {
        let rest = [self.stamp().as_str(), "\t", state, "\t", &reduced(reason)].concat();
        upsert(&self.folder, ".results", name, &rest);
    }

    /// `chan_told_set <keys, comma separated> <channels>`: one row for each key; nothing when no channel took the message.
    pub(super) fn set_told(&self, keys: &str, channels: &[String]) {
        let chans = channels.join(",");
        if chans.is_empty() {
            return;
        }
        for key in keys.split(',').filter(|key| !key.is_empty()) {
            let rest = [self.stamp().as_str(), "\t", &chans].concat();
            upsert(&self.folder, ".told", key, &rest);
        }
    }
}
