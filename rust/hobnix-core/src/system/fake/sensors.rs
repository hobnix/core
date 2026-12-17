//! A fake of the processor and the sensors: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::sensors::{Chip, Sensors};

/// The fake [`Sensors`].
#[derive(Debug, Clone, Default)]
pub struct FakeSensors {
    /// The text of `/proc/cpuinfo`; None when it cannot be read.
    pub cpu_info: Option<String>,
    /// The chips.
    pub chips: Vec<Chip>,
}

impl Sensors for FakeSensors {
    fn cpu_info(&self) -> Result<Option<String>, SystemError> {
        Ok(self.cpu_info.clone())
    }

    fn chips(&self) -> Result<Vec<Chip>, SystemError> {
        Ok(self.chips.clone())
    }
}
