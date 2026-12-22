//! What the notification channels tell and are told.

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

/// One message handed to a channel.
#[derive(Debug, Clone)]
pub struct Delivery<'a> {
    /// The category (`CH_CATEGORY` of the provider).
    pub category: &'a str,
    /// The JSON of the event behind the message; empty when there is none.
    pub payload_file: &'a str,
    /// The priority.
    pub priority: &'a str,
    /// The title.
    pub title: &'a str,
    /// The message.
    pub message: &'a str,
}

/// What a provider said to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendAnswer {
    /// Whether it ended with exit code 0.
    pub is_good: bool,
    /// What it said on its error output: one line with every secret of the channel taken out; empty when nothing is left.
    pub said: String,
}
