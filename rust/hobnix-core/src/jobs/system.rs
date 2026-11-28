//! The two questions that need the machine, behind a trait so that tests use a fake.

use super::timestamp::now_epoch_seconds;
use crate::system::Host;

/// The two questions that need the machine.
pub trait System {
    /// True when systemd says the unit is active or activating; any other answer (or no systemctl) means it is gone.
    fn unit_alive(&self, unit: &str) -> bool;
    /// Boot time as seconds since the epoch, or None when unknown.
    fn boot_time(&self) -> Option<f64>;
}

/// The real machine, asked through the system layer.
impl System for Host {
    fn unit_alive(&self, unit: &str) -> bool {
        self.systemd().is_unit_active(unit)
    }

    fn boot_time(&self) -> Option<f64> {
        let uptime = self.kernel().uptime_seconds().ok()?;
        uptime.is_finite().then(|| now_epoch_seconds() - uptime)
    }
}
