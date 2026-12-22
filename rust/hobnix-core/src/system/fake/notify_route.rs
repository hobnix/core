//! A fake of the routing facts: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::notify_route::NotifyRoute;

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

    fn footer_time(&self) -> Result<String, SystemError> {
        Ok(self.stamp.clone())
    }
}
