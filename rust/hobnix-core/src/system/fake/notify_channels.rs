//! A fake of the notification channels: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::notify_channels::{Channel, ChannelSource, NotifyChannels, ProviderAnswer};
use std::collections::BTreeMap;

/// The fake [`NotifyChannels`].
#[derive(Debug, Clone, Default)]
pub struct FakeNotifyChannels {
    /// The channels as the text of their files, in the order they are listed: name, whether it is derived, text.
    pub channels: Vec<(String, bool, String)>,
    /// The change calls.
    pub changes: crate::system::fake::Changes,
    /// The text of `.told`.
    pub told: Option<String>,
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
