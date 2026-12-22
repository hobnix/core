//! The settings a channel file can point to and the files that stand for them (`_chan_setting`, `setting_get` of the scripts).

use super::{ChannelFiles, ChannelSource, derived_conf};
use std::fs;
use std::path::PathBuf;

/// The knobs, by the setting each stands in for.
pub(super) const KNOBS: [(&str, &str); 4] = [
    ("notifyUrl", "HS_NOTIFY_URL"),
    ("notifyUrlSecond", "HS_NOTIFY_URL_SECOND"),
    ("notifySecondMinPriority", "HS_NOTIFY_SECOND_MIN"),
    ("heartbeatUrl", "HS_HEARTBEAT_URL"),
];

impl ChannelFiles {
    pub(super) fn is_migrated(&self) -> bool {
        fs::metadata(self.folder.join(".migrated")).is_ok()
    }

    /// The text of the setting as `_chan_setting` of the script reads it.
    pub(super) fn setting(&self, key: &str) -> String {
        match key {
            "notifyUrl" | "notifyUrlSecond" | "heartbeatUrl" => self.knob_or_stored(key),
            "notifySecondMinPriority" => Some(self.knob_or_stored(key))
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| "high".to_string()),
            other if is_setting_name(other) => self.stored(other),
            _ => String::new(),
        }
    }

    /// The test knob of the setting when it is set, else the stored value.
    pub(super) fn knob_or_stored(&self, key: &str) -> String {
        self.knobs
            .get(key)
            .cloned()
            .unwrap_or_else(|| self.stored(key))
    }

    /// `setting_get`: the first line of the settings file, else of the old file Nix writes; empty when set nowhere.
    pub(super) fn stored(&self, key: &str) -> String {
        let (file, legacy) = match key {
            "notifyUrl" => (self.state_folder.join("notify-url"), Some("notify-url")),
            "heartbeatUrl" => (
                self.state_folder.join("heartbeat-url"),
                Some("heartbeat-url"),
            ),
            other => (self.settings_folder.join(other), legacy_file(other)),
        };
        let first_line = |path: PathBuf| {
            fs::read(path).ok().map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .split('\n')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
        };
        first_line(file)
            .or_else(|| legacy.and_then(|name| first_line(self.etc_folder.join(name))))
            .unwrap_or_default()
    }

    pub(super) fn derived(&self, name: &str) -> Option<String> {
        derived_conf(name, &|key| self.setting(key))
    }

    pub(super) fn file_of(&self, name: &str) -> Option<PathBuf> {
        // a name is one file name: one with a `/` is no channel
        (!name.is_empty() && !name.contains('/')).then(|| self.folder.join(format!("{name}.conf")))
    }

    pub(super) fn source_of(&self, name: &str) -> Option<ChannelSource> {
        if self
            .file_of(name)
            .is_some_and(|file| fs::metadata(file).is_ok())
        {
            return Some(ChannelSource::File);
        }
        let derivable = name == "heartbeat" || !self.is_migrated();
        (derivable && self.derived(name).is_some()).then_some(ChannelSource::Derived)
    }
}

/// `^[A-Za-z][A-Za-z0-9]{0,40}$`.
pub(super) fn is_setting_name(key: &str) -> bool {
    let mut characters = key.chars();
    key.len() <= 41
        && characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|character| character.is_ascii_alphanumeric())
}

/// The old file in `/etc/hs` of a setting (`_setting_legacy`), when it has one besides `notifyUrl` and `heartbeatUrl`.
pub(super) fn legacy_file(key: &str) -> Option<&'static str> {
    match key {
        "language" => Some("language"),
        "icons" => Some("icons"),
        "loginMessage" => Some("login-message"),
        "backupNewShares" => Some("backup-new-shares"),
        _ => None,
    }
}
