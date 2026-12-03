//! The real refresh signal: `live.sh refresh`, until the core sends its own (P6).

use super::Signals;
use crate::Error;
use crate::Result;
use crate::ops::Resource;
use crate::system::Host;

/// [`Signals`] through the scripts of `host`.
#[derive(Debug, Clone, Copy)]
pub struct LiveSignals<'a> {
    /// The machine whose scripts send the signal.
    pub host: &'a Host,
}

impl Signals for LiveSignals<'_> {
    fn refresh(&self, resources: &[Resource]) -> Result<()> {
        let names: Vec<String> = resources.iter().map(ToString::to_string).collect();
        self.host
            .scripts()
            .refresh_live(&names)
            .map_err(Error::from)
    }
}
