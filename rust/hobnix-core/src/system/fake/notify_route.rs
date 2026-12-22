//! A fake of the routing facts: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::notify_route::NotifyRoute;

/// One held message: title, message, priority, category.
type HeldMessage = (String, String, String, String);

/// The fake [`NotifyRoute`].
#[derive(Debug, Clone, Default)]
pub struct FakeNotifyRoute {
    /// The quiet hours, such as `22:00-07:00`.
    pub quiet_hours: String,
    /// The time of day, `HH:MM`.
    pub now_hm: String,
    /// The held messages.
    pub held: usize,
    /// The name of the host.
    pub host: String,
    /// The time of the footer.
    pub stamp: String,
    /// What was held: title, message, priority, category.
    pub kept: std::sync::Arc<std::sync::Mutex<Vec<HeldMessage>>>,
    /// The title and text of the digest of the held messages, when there are some.
    pub digest: Option<(String, String)>,
    /// The lines written to the journal.
    pub journal_lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// How often the held messages were cleared.
    pub cleared: std::sync::Arc<std::sync::Mutex<usize>>,
}

impl NotifyRoute for FakeNotifyRoute {
    fn quiet_hours(&self) -> Result<String, SystemError> {
        Ok(self.quiet_hours.clone())
    }

    fn now_hm(&self) -> Result<String, SystemError> {
        Ok(self.now_hm.clone())
    }

    fn held_count(&self) -> Result<usize, SystemError> {
        Ok(self.held)
    }

    fn host_name(&self) -> Result<String, SystemError> {
        Ok(self.host.clone())
    }

    fn hold(
        &self,
        title: &str,
        message: &str,
        priority: &str,
        category: &str,
    ) -> Result<bool, SystemError> {
        if let Ok(mut kept) = self.kept.lock() {
            kept.push((
                title.to_string(),
                message.to_string(),
                priority.to_string(),
                category.to_string(),
            ));
        }
        Ok(true)
    }

    fn held_digest(&self) -> Result<Option<(String, String)>, SystemError> {
        Ok(self.digest.clone())
    }

    fn clear_held(&self) -> Result<(), SystemError> {
        if let Ok(mut cleared) = self.cleared.lock() {
            *cleared += 1;
        }
        Ok(())
    }

    fn journal(&self, line: &str) -> Result<(), SystemError> {
        if let Ok(mut lines) = self.journal_lines.lock() {
            lines.push(line.to_string());
        }
        Ok(())
    }

    fn machine_name(&self) -> Result<String, SystemError> {
        Ok(self.host.clone())
    }

    fn footer_time(&self) -> Result<String, SystemError> {
        Ok(self.stamp.clone())
    }
}
