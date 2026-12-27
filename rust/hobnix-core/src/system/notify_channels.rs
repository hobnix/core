//! The notification channels (ADR 0036 SA1, ADR 0044 H7): the files of `/var/lib/hs/notify-channels`, the channels that are derived
//! from the old settings while nothing is migrated, and what a channel's provider says about it (`check`, `where`). The settings of a
//! channel are secrets: they are kept as [`Secret`] and reach a provider on its input only (`scripts/lib/channel-stdin.sh`), never in
//! its environment or arguments. This is `scripts/lib/channels.sh`; nothing is sent and nothing is written.

mod contract;
mod files;
mod parse;
mod records;
mod told;
mod types;
mod write;

use super::config::Config;
use super::error::SystemError;
use super::notify_providers::{ProviderScripts, is_provider_name};
use crate::Secret;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub use self::contract::NotifyChannels;
use self::files::KNOBS;
pub use self::parse::Channel;
use self::parse::derived_conf;
pub(crate) use self::parse::parse_conf;
pub use self::types::{ChannelSource, Delivery, ProviderAnswer, SendAnswer, SettingsCheck};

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
    /// `HS_NOW`: the time a record gets when it is set (the test knob; an empty one is no knob).
    now_knob: Option<String>,
}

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
            now_knob: config.filled("HS_NOW").map(str::to_string),
        }
    }
}

impl ChannelFiles {
    /// `chan_conf`: where the channel is defined and its text.
    fn text_of(&self, name: &str) -> Option<(ChannelSource, String)> {
        let source = self.source_of(name)?;
        let text = match source {
            ChannelSource::File => {
                let bytes = self.file_of(name).and_then(|file| fs::read(file).ok())?;
                String::from_utf8_lossy(&bytes).into_owned()
            }
            ChannelSource::Derived => self.derived(name).unwrap_or_default(),
        };
        Some((source, text))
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

    fn send(
        &self,
        channel: &Channel,
        delivery: &Delivery<'_>,
    ) -> Result<Option<SendAnswer>, SystemError> {
        if !is_provider_name(&channel.provider) {
            return Ok(None);
        }
        let masks: Vec<Secret> = channel
            .settings
            .values()
            .map(|value| Secret::new(value.expose()))
            .collect();
        Ok(self
            .providers
            .send(
                &channel.provider,
                &channel.delivery_input(delivery),
                &masks,
                delivery,
            )
            .map(|(is_good, said)| SendAnswer { is_good, said }))
    }

    fn record_result(&self, name: &str, state: &str, reason: &str) -> Result<(), SystemError> {
        self.set_result(name, state, reason);
        Ok(())
    }

    fn record_told(&self, keys: &str, channels: &[String]) -> Result<(), SystemError> {
        self.set_told(keys, channels);
        Ok(())
    }

    fn conf_text(&self, name: &str) -> Result<Option<Secret>, SystemError> {
        Ok(self.text_of(name).map(|(_, text)| Secret::new(text)))
    }

    fn conf_channel(&self, name: &str, text: &Secret) -> Result<Channel, SystemError> {
        Ok(parse_conf(
            name,
            ChannelSource::File,
            text.expose(),
            &|key| self.setting(key),
        ))
    }

    fn check_channel(
        &self,
        channel: &Channel,
        shown: &[&str],
    ) -> Result<Option<SettingsCheck>, SystemError> {
        if !is_provider_name(&channel.provider) {
            return Ok(None);
        }
        let masks: Vec<Secret> = channel
            .settings
            .iter()
            .filter(|(key, _)| !shown.contains(&key.as_str()))
            .map(|(_, value)| Secret::new(value.expose()))
            .collect();
        Ok(self
            .providers
            .check_input(&channel.provider, &channel.provider_input(), &masks)
            .map(|(is_good, said)| SettingsCheck { is_good, said }))
    }

    fn write(&self, name: &str, text: &Secret) -> Result<bool, SystemError> {
        Ok(self.save(name, text.expose()))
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
        let Some((source, text)) = self.text_of(name) else {
            return Ok(None);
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
