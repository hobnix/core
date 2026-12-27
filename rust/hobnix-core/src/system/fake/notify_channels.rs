//! A fake of the notification channels: what a test puts in is what it gets.

use crate::Secret;
use crate::system::error::SystemError;
use crate::system::notify_channels::{
    Channel, ChannelSource, Delivery, NotifyChannels, ProviderAnswer, SendAnswer, SettingsCheck,
};
use std::collections::BTreeMap;

/// What `check` of unsaved settings was asked about: the provider and the keys, a secret one marked.
type CheckedSettings = (String, Vec<String>);

/// The fake [`NotifyChannels`].
#[derive(Debug, Clone, Default)]
pub struct FakeNotifyChannels {
    /// The channels as the text of their files, in the order they are listed: name, whether it is derived, text.
    pub channels: Vec<(String, bool, String)>,
    /// What `check` of unsaved settings answers, by provider; a provider that is not here cannot run.
    pub checks: BTreeMap<String, SettingsCheck>,
    /// The settings `check` was asked about: provider, then the keys with a secret marked, newest last.
    pub checked: std::sync::Arc<std::sync::Mutex<Vec<CheckedSettings>>>,
    /// The change calls.
    pub changes: crate::system::fake::Changes,
    /// The text of `.told`.
    pub told: Option<String>,
    /// What a provider answers to a message, by channel; a channel that is not here cannot run its provider.
    pub sends: BTreeMap<String, SendAnswer>,
    /// The messages handed to a provider: channel, category, payload file, priority, title and message, tab separated; newest last.
    pub sent: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// A write of a channel file fails.
    pub write_fails: bool,
    /// The folder of the channels cannot be read by this caller.
    pub unreadable: bool,
    /// The lines of the last send of a channel.
    pub results: BTreeMap<String, Vec<String>>,
    /// What a provider answers to a word, by provider and word.
    pub answers: BTreeMap<(String, String), ProviderAnswer>,
    /// The settings a provider was started with, as text: provider, word and the lines on its input; newest last.
    pub asked: std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>,
}

impl NotifyChannels for FakeNotifyChannels {
    fn names(&self) -> Result<Vec<String>, SystemError> {
        Ok(self
            .channels
            .iter()
            .map(|(name, _, _)| name.clone())
            .collect())
    }

    fn check_settings(
        &self,
        provider: &str,
        texts: &[(String, String)],
        secrets: &[(String, Secret)],
    ) -> Result<Option<SettingsCheck>, SystemError> {
        if let Ok(mut checked) = self.checked.lock() {
            let mut keys: Vec<String> = texts.iter().map(|(key, _)| key.clone()).collect();
            keys.extend(secrets.iter().map(|(key, _)| format!("{key} (secret)")));
            checked.push((provider.to_string(), keys));
        }
        Ok(self.checks.get(provider).cloned())
    }

    fn send(
        &self,
        channel: &Channel,
        delivery: &Delivery<'_>,
    ) -> Result<Option<SendAnswer>, SystemError> {
        if let Ok(mut sent) = self.sent.lock() {
            sent.push(
                [
                    channel.name.as_str(),
                    delivery.category,
                    delivery.payload_file,
                    delivery.priority,
                    delivery.title,
                    delivery.message,
                ]
                .join("\t"),
            );
        }
        Ok(self.sends.get(&channel.name).cloned())
    }

    fn record_result(&self, name: &str, state: &str, reason: &str) -> Result<(), SystemError> {
        self.changes
            .record(format!("result {name} {state} {reason}"));
        Ok(())
    }

    fn record_told(&self, keys: &str, channels: &[String]) -> Result<(), SystemError> {
        self.changes
            .record(format!("told {keys} {}", channels.join(",")));
        Ok(())
    }

    fn conf_text(&self, name: &str) -> Result<Option<Secret>, SystemError> {
        Ok(self
            .channels
            .iter()
            .find(|(candidate, _, _)| candidate == name)
            .map(|(_, _, text)| Secret::new(text.as_str())))
    }

    fn conf_channel(&self, name: &str, text: &Secret) -> Result<Channel, SystemError> {
        Ok(crate::system::notify_channels::parse_conf(
            name,
            ChannelSource::File,
            text.expose(),
            &|_| String::new(),
        ))
    }

    fn check_channel(
        &self,
        channel: &Channel,
        _shown: &[&str],
    ) -> Result<Option<SettingsCheck>, SystemError> {
        Ok(self.checks.get(&channel.provider).cloned())
    }

    fn write(&self, name: &str, text: &Secret) -> Result<bool, SystemError> {
        self.changes
            .record(format!("write {name} {}", text.expose().replace('\n', "|")));
        Ok(!self.write_fails)
    }

    fn migrate(&self) -> Result<bool, SystemError> {
        self.changes.record("migrate".to_string());
        Ok(!self.write_fails)
    }

    fn remove(&self, name: &str) -> Result<bool, SystemError> {
        self.changes.record(format!("remove {name}"));
        Ok(!self.write_fails)
    }

    fn prune_told(&self, keep: &[String]) -> Result<(), SystemError> {
        self.changes
            .record(format!("prune_told {}", keep.join(",")));
        Ok(())
    }

    fn told_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.told.clone())
    }

    fn is_folder_unreadable(&self) -> Result<bool, SystemError> {
        Ok(self.unreadable)
    }

    fn load(&self, name: &str) -> Result<Option<Channel>, SystemError> {
        Ok(self
            .channels
            .iter()
            .find(|(candidate, _, _)| candidate == name)
            .map(|(name, derived, text)| {
                let source = if *derived {
                    ChannelSource::Derived
                } else {
                    ChannelSource::File
                };
                crate::system::notify_channels::parse_conf(name, source, text, &|_| String::new())
            }))
    }

    fn last_results(&self, name: &str) -> Result<Vec<String>, SystemError> {
        Ok(self.results.get(name).cloned().unwrap_or_default())
    }

    fn ask_provider(
        &self,
        channel: &Channel,
        word: &str,
    ) -> Result<Option<ProviderAnswer>, SystemError> {
        if let Ok(mut asked) = self.asked.lock() {
            asked.push((
                channel.provider.clone(),
                word.to_string(),
                channel.provider_input().expose().to_string(),
            ));
        }
        Ok(self
            .answers
            .get(&(channel.provider.clone(), word.to_string()))
            .cloned())
    }
}
