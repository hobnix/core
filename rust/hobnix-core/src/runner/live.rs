//! The real refresh signal: `live.sh refresh`, until the core sends its own (P6), and the success push through notify.sh (JR23).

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

    fn pushed_done(&self, description: &str) -> Result<()> {
        // the shell job's text (lib/job.sh)
        self.host
            .scripts()
            .notify("ok", "hs", &format!("{description} finished"))
            .map_err(Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};

    #[test]
    fn the_push_of_an_instance_start_names_what_finished() {
        let scripts = FakeScripts::default();
        let changes = scripts.changes.clone();
        let host = Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(scripts),
        );
        // the text run_change gives for `instance start web` (runner/table/tests.rs)
        LiveSignals { host: &host }
            .pushed_done("Start an instance: web")
            .expect("sent");
        assert_eq!(
            changes.calls(),
            ["notify ok hs: Start an instance: web finished"]
        );
    }
}
