//! A fake of the providers of the notification channels: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::notify_providers::{NotifyProviders, ProviderInfo};

/// The fake [`NotifyProviders`].
#[derive(Debug, Clone, Default)]
pub struct FakeNotifyProviders {
    /// The providers, in the order they are listed.
    pub providers: Vec<ProviderInfo>,
}

impl NotifyProviders for FakeNotifyProviders {
    fn providers(&self) -> Result<Vec<ProviderInfo>, SystemError> {
        Ok(self.providers.clone())
    }

    fn describe(&self, name: &str) -> Result<Option<ProviderInfo>, SystemError> {
        Ok(self
            .providers
            .iter()
            .find(|info| info.name == name)
            .cloned())
    }
}
