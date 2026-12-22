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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::SystemErrorKind;
    use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};

    fn host(uptime: Result<f64, SystemErrorKind>) -> Host {
        Host::with(
            Box::new(FakeSystemd {
                active: vec!["hs-job-live"],
                ..FakeSystemd::default()
            }),
            Box::new(FakeKernel {
                uptime,
                ..FakeKernel::default()
            }),
            Box::new(FakeScripts::default()),
        )
    }

    #[test]
    fn a_unit_is_alive_when_systemd_says_so() {
        assert!(host(Ok(1.0)).unit_alive("hs-job-live"));
        assert!(!host(Ok(1.0)).unit_alive("hs-job-gone"));
    }

    #[test]
    fn the_boot_time_is_now_less_the_uptime_or_unknown() {
        let before = now_epoch_seconds();
        let boot = host(Ok(100.0)).boot_time().expect("known");
        assert!(boot >= before - 100.0 && boot <= now_epoch_seconds() - 100.0);
        assert_eq!(host(Ok(f64::NAN)).boot_time(), None);
        assert_eq!(host(Err(SystemErrorKind::Unparsable)).boot_time(), None);
    }
}
