//! The writes of the channel files, byte for byte as scripts/lib/channels.sh does them (`chan_migrate`, `chan_remove`) and `setting_unset`:
//! the folder is `0700`, a file `0600`, a file is written as `<name>.conf.new` and moved into place. There is no lock (the script takes none;
//! the lock is an item of 0.16, #1775).

use super::ChannelFiles;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

/// The channels the old settings can stand for, in the order `chan_migrate` writes them.
const DERIVED: [&str; 3] = ["main", "second", "heartbeat"];

impl ChannelFiles {
    /// `mkdir -p`, then `chmod 700` of the folder, both under `umask 077`.
    fn make_folder(&self) -> bool {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)
            .is_ok()
            && fs::set_permissions(&self.folder, fs::Permissions::from_mode(0o700)).is_ok()
    }

    /// `chan_write`: the text into `<name>.conf.new` (`0600`), then moved over `<name>.conf`.
    fn write_conf(&self, name: &str, text: &str) -> bool {
        let Some(file) = self.file_of(name) else {
            return false;
        };
        let temporary = self.folder.join(format!("{name}.conf.new"));
        let written = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)
            .and_then(|mut handle| handle.write_all(text.as_bytes()))
            .is_ok();
        written && fs::rename(&temporary, &file).is_ok()
    }

    /// `chan_migrate`: the channels of the old settings as files, then the marker; nothing when the marker is there. False when a write
    /// failed.
    /// `chan_write`: the folder, then the file.
    pub(super) fn save(&self, name: &str, text: &str) -> bool {
        self.make_folder() && self.write_conf(name, text)
    }

    pub(super) fn migrate_files(&self) -> bool {
        if self.is_migrated() {
            return true;
        }
        if !self.make_folder() {
            return false;
        }
        for name in DERIVED {
            let present = self
                .file_of(name)
                .is_some_and(|file| fs::metadata(file).is_ok());
            if present {
                continue;
            }
            let Some(text) = self.derived(name) else {
                continue;
            };
            if !self.write_conf(name, &text) {
                return false;
            }
        }
        write_marker(&self.folder.join(".migrated"))
    }

    /// `rm -f <name>.conf`: false when the file is there and cannot be removed.
    pub(super) fn remove_file(&self, name: &str) -> bool {
        let Some(file) = self.file_of(name) else {
            return true;
        };
        match fs::remove_file(file) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
    }

    /// `setting_unset heartbeatUrl`: `rm -f` of the file the setting has.
    pub(super) fn unset_heartbeat(&self) -> bool {
        match fs::remove_file(self.state_folder.join("heartbeat-url")) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
    }
}

/// `: > file` under `umask 077`.
fn write_marker(path: &Path) -> bool {
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .is_ok()
}
