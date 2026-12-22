//! The notification channels, read only (ADR 0036 SA1, ADR 0044 H7): the files of `/var/lib/hs/notify-channels`, the channels that are derived
//! from the old settings while nothing is migrated, and what a channel's provider says about it (`check`, `where`). The settings of a
//! channel are secrets: they are kept as [`Secret`] and reach a provider on its input only (`scripts/lib/channel-stdin.sh`), never in
//! its environment or arguments. This is `scripts/lib/channels.sh`; nothing is sent and nothing is written.

mod parse;
mod told;
mod write;

use super::config::Config;
use super::error::SystemError;
use super::notify_providers::{ProviderScripts, is_provider_name};
use crate::Secret;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;

pub use self::parse::Channel;
use self::parse::derived_conf;
pub(crate) use self::parse::parse_conf;

/// Where a channel is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelSource {
    /// A file `<name>.conf` in the folder of the channels.
    File,
    /// The old settings (`notifyUrl`, `notifyUrlSecond`, `heartbeatUrl`), as long as nothing is migrated.
    Derived,
}

impl ChannelSource {
    /// The word of the script.
    pub fn word(self) -> &'static str {
        match self {
            ChannelSource::File => "file",
            ChannelSource::Derived => "derived",
        }
    }
}

/// What a provider printed and whether it ended well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderAnswer {
    /// The standard output of the provider.
    pub text: String,
    /// Whether the provider ended with exit code 0.
    pub is_good: bool,
}

/// What a provider said to `check` of settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsCheck {
    /// Whether it ended with exit code 0.
    pub is_good: bool,
    /// What it said on its error output, without the line breaks at the end; empty when none is kept.
    pub said: String,
}

/// The notification channels.
pub trait NotifyChannels: fmt::Debug + Send + Sync {
    /// Read. Every channel name: `main` first, then the others in the order of the bytes.
    ///
    /// # Errors
    /// None today.
    fn names(&self) -> Result<Vec<String>, SystemError>;

    /// Read. Whether the folder of the channels is there and this process cannot read it (`[ -d dir ] && [ ! -r dir ]`: it is for root only).
    ///
    /// # Errors
    /// None today.
    fn is_folder_unreadable(&self) -> Result<bool, SystemError>;

    /// Read. The text of the file that keeps which channels took the last message about each problem (`.told` in the folder of the channels:
    /// key, time and the channels, tab separated); None when there is none.
    ///
    /// # Errors
    /// None today.
    fn told_text(&self) -> Result<Option<String>, SystemError>;

    /// Change. Forgets the channels told about every problem that is not in `keep` (`chan_told_prune`); the file is left alone when it cannot be
    /// written or does not exist.
    ///
    /// # Errors
    /// None today.
    fn prune_told(&self, keep: &[String]) -> Result<(), SystemError>;

    /// Read. What the provider says to `check` of settings that are not saved yet (`notify plan add`): whether it ended well and what it said on
    /// its error output. A secret never goes in the environment, and when one is among the settings the error output is kept as one line with
    /// every secret taken out of it (the process runner's scrubbed mode): empty when nothing is left. None when the provider cannot run.
    ///
    /// # Errors
    /// None today.
    fn check_settings(
        &self,
        provider: &str,
        texts: &[(String, String)],
        secrets: &[(String, Secret)],
    ) -> Result<Option<SettingsCheck>, SystemError>;

    /// Change. `chan_migrate`: writes the channels derived from the old settings as files and the marker `.migrated` (nothing when it is
    /// there). False when a file could not be written.
    ///
    /// # Errors
    /// None today.
    fn migrate(&self) -> Result<bool, SystemError>;

    /// Change. `chan_remove`: deletes the file of the channel (`rm -f`); with the name `heartbeat` it also clears the setting `heartbeatUrl`,
    /// or the channel would be derived again. False when a file could not be removed.
    ///
    /// # Errors
    /// None today.
    fn remove(&self, name: &str) -> Result<bool, SystemError>;

    /// Read. The channel `name` with its references to settings resolved; None when there is none (or it cannot be read).
    ///
    /// # Errors
    /// None today.
    fn load(&self, name: &str) -> Result<Option<Channel>, SystemError>;

    /// Read. What happened to the last send to the channel: `time`, `ok|failed` and a short reason, tab separated, one line for each line
    /// of the file that names the channel; none when nothing was sent.
    ///
    /// # Errors
    /// None today.
    fn last_results(&self, name: &str) -> Result<Vec<String>, SystemError>;

    /// Read. What the provider of `channel` prints for `word` (`check` or `where`) when it gets the settings of the channel on its input;
    /// None when it cannot run.
    ///
    /// # Errors
    /// None today.
    fn ask_provider(
        &self,
        channel: &Channel,
        word: &str,
    ) -> Result<Option<ProviderAnswer>, SystemError>;
}

/// The [`NotifyChannels`] of this machine.
#[derive(Debug)]
pub(crate) struct ChannelFiles {
    folder: PathBuf,
    state_folder: PathBuf,
    settings_folder: PathBuf,
    etc_folder: PathBuf,
    /// The test knobs `HS_NOTIFY_URL`, `HS_NOTIFY_URL_SECOND`, `HS_NOTIFY_SECOND_MIN` and `HS_HEARTBEAT_URL`: set, also when empty, they win.
    knobs: BTreeMap<&'static str, String>,
    providers: ProviderScripts,
}

/// The knobs, by the setting each stands in for.
const KNOBS: [(&str, &str); 4] = [
    ("notifyUrl", "HS_NOTIFY_URL"),
    ("notifyUrlSecond", "HS_NOTIFY_URL_SECOND"),
    ("notifySecondMinPriority", "HS_NOTIFY_SECOND_MIN"),
    ("heartbeatUrl", "HS_HEARTBEAT_URL"),
];

impl ChannelFiles {
    pub(crate) fn new(config: &Config) -> ChannelFiles {
        let state_folder = config.state_folder();
        ChannelFiles {
            folder: config
                .filled("HS_NOTIFY_CHANNELS_DIR")
                .map_or_else(|| state_folder.join("notify-channels"), PathBuf::from),
            settings_folder: config.settings_folder(),
            etc_folder: config.etc_folder(),
            knobs: KNOBS
                .iter()
                .filter_map(|(setting, knob)| {
                    config.text(knob).map(|value| (*setting, value.to_string()))
                })
                .collect(),
            state_folder,
            providers: ProviderScripts::new(config),
        }
    }

    fn is_migrated(&self) -> bool {
        fs::metadata(self.folder.join(".migrated")).is_ok()
    }

    /// The text of the setting as `_chan_setting` of the script reads it.
    fn setting(&self, key: &str) -> String {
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
    fn knob_or_stored(&self, key: &str) -> String {
        self.knobs
            .get(key)
            .cloned()
            .unwrap_or_else(|| self.stored(key))
    }

    /// `setting_get`: the first line of the settings file, else of the old file Nix writes; empty when set nowhere.
    fn stored(&self, key: &str) -> String {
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

    fn derived(&self, name: &str) -> Option<String> {
        derived_conf(name, &|key| self.setting(key))
    }

    fn file_of(&self, name: &str) -> Option<PathBuf> {
        // a name is one file name: one with a `/` is no channel
        (!name.is_empty() && !name.contains('/')).then(|| self.folder.join(format!("{name}.conf")))
    }

    fn source_of(&self, name: &str) -> Option<ChannelSource> {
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
fn is_setting_name(key: &str) -> bool {
    let mut characters = key.chars();
    key.len() <= 41
        && characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|character| character.is_ascii_alphanumeric())
}

/// The old file in `/etc/hs` of a setting (`_setting_legacy`), when it has one besides `notifyUrl` and `heartbeatUrl`.
fn legacy_file(key: &str) -> Option<&'static str> {
    match key {
        "language" => Some("language"),
        "icons" => Some("icons"),
        "loginMessage" => Some("login-message"),
        "backupNewShares" => Some("backup-new-shares"),
        _ => None,
    }
}

impl NotifyChannels for ChannelFiles {
    fn names(&self) -> Result<Vec<String>, SystemError> {
        let mut names: Vec<String> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let stem = name.strip_suffix(".conf")?.to_string();
                (!name.starts_with('.')).then_some(stem)
            })
            .collect();
        for name in ["main", "second", "heartbeat"] {
            let skipped = name != "heartbeat" && self.is_migrated();
            let has_file = self
                .file_of(name)
                .is_some_and(|file| fs::metadata(file).is_ok());
            if !skipped && !has_file && self.derived(name).is_some() {
                names.push(name.to_string());
            }
        }
        names.sort();
        names.dedup();
        // `main` first
        if let Some(position) = names.iter().position(|name| name == "main") {
            let main = names.remove(position);
            names.insert(0, main);
        }
        Ok(names)
    }

    fn check_settings(
        &self,
        provider: &str,
        texts: &[(String, String)],
        secrets: &[(String, Secret)],
    ) -> Result<Option<SettingsCheck>, SystemError> {
        if !is_provider_name(provider) {
            return Ok(None);
        }
        Ok(self
            .providers
            .check_settings(provider, texts, secrets)
            .map(|(is_good, said)| SettingsCheck { is_good, said }))
    }

    fn prune_told(&self, keep: &[String]) -> Result<(), SystemError> {
        told::prune(&self.folder, keep);
        Ok(())
    }

    fn told_text(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read(self.folder.join(".told"))
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn is_folder_unreadable(&self) -> Result<bool, SystemError> {
        Ok(self.folder.is_dir() && fs::read_dir(&self.folder).is_err())
    }

    fn migrate(&self) -> Result<bool, SystemError> {
        Ok(self.migrate_files())
    }

    fn remove(&self, name: &str) -> Result<bool, SystemError> {
        let removed = self.remove_file(name);
        Ok(if name == "heartbeat" {
            removed && self.unset_heartbeat()
        } else {
            removed
        })
    }

    fn load(&self, name: &str) -> Result<Option<Channel>, SystemError> {
        let Some(source) = self.source_of(name) else {
            return Ok(None);
        };
        let text = match source {
            ChannelSource::File => {
                let Some(bytes) = self.file_of(name).and_then(|file| fs::read(file).ok()) else {
                    return Ok(None);
                };
                String::from_utf8_lossy(&bytes).into_owned()
            }
            ChannelSource::Derived => self.derived(name).unwrap_or_default(),
        };
        Ok(Some(parse_conf(name, source, &text, &|key| {
            self.setting(key)
        })))
    }

    fn last_results(&self, name: &str) -> Result<Vec<String>, SystemError> {
        let Ok(bytes) = fs::read(self.folder.join(".results")) else {
            return Ok(Vec::new());
        };
        let text = String::from_utf8_lossy(&bytes);
        Ok(text
            .split('\n')
            .filter_map(|line| {
                let mut fields = line.split('\t');
                (fields.next() == Some(name)).then(|| {
                    let time = fields.next().unwrap_or_default();
                    let state = fields.next().unwrap_or_default();
                    let reason = fields
                        .next()
                        .filter(|reason| !reason.is_empty())
                        .unwrap_or("-");
                    format!("{time}\t{state}\t{reason}")
                })
            })
            .collect())
    }

    fn ask_provider(
        &self,
        channel: &Channel,
        word: &str,
    ) -> Result<Option<ProviderAnswer>, SystemError> {
        if !is_provider_name(&channel.provider) {
            return Ok(None);
        }
        let settings: Secret = channel.provider_input();
        Ok(self
            .providers
            .ask(&channel.provider, word, Some(&settings))
            .map(|(text, is_good)| ProviderAnswer { text, is_good }))
    }
}
