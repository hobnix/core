//! The interface of the notification channels, so a test uses a fake.

use super::{Channel, Delivery, ProviderAnswer, SendAnswer, SettingsCheck};
use crate::Secret;
use crate::system::error::SystemError;
use std::fmt;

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

    /// Read. The text of the channel as its file holds it, a derived one as it would be written (`chan_conf`): references are not resolved.
    /// None when there is no such channel.
    ///
    /// # Errors
    /// None today.
    fn conf_text(&self, name: &str) -> Result<Option<Secret>, SystemError>;

    /// Read. The channel that this text describes, its references resolved (`chan_load_text`): to check it before it is written.
    ///
    /// # Errors
    /// None today.
    fn conf_channel(&self, name: &str, text: &Secret) -> Result<Channel, SystemError>;

    /// Read. What the provider's `check` says about this channel; its settings go on the input of that program. `shown` are the settings that
    /// are no secret; every other value is taken out of what the provider says. None when the provider cannot run.
    ///
    /// # Errors
    /// None today.
    fn check_channel(
        &self,
        channel: &Channel,
        shown: &[&str],
    ) -> Result<Option<SettingsCheck>, SystemError>;

    /// Change. Writes the file of the channel (`chan_write`): the folder `0700`, the file `0600`, moved into place. False when it cannot.
    ///
    /// # Errors
    /// None today.
    fn write(&self, name: &str, text: &Secret) -> Result<bool, SystemError>;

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

    /// Change. Hands one message to the provider of `channel`: `<provider>.sh send <priority> <title> <message>`, the settings on its input,
    /// never in its environment. None when the provider cannot run.
    ///
    /// # Errors
    /// None today.
    fn send(
        &self,
        channel: &Channel,
        delivery: &Delivery<'_>,
    ) -> Result<Option<SendAnswer>, SystemError>;

    /// Change. `chan_result_set`: what happened to the last send to the channel (`state` is `ok` or `failed`; the reason is cut down to one
    /// short line). A write that fails is ignored.
    ///
    /// # Errors
    /// None today.
    fn record_result(&self, name: &str, state: &str, reason: &str) -> Result<(), SystemError>;

    /// Change. `chan_told_set`: the channels took the last message about the problems in `keys` (comma separated). A write that fails is
    /// ignored.
    ///
    /// # Errors
    /// None today.
    fn record_told(&self, keys: &str, channels: &[String]) -> Result<(), SystemError>;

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
