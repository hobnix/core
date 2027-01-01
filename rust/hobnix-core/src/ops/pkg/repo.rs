//! `pkg repo add` and `pkg repo remove`: the repositories a person adds (`add` and `remove` of `scripts/pkg_repo.py`, and the checks of
//! `hs sys pkg plan|start repo-add|repo-remove`). Only a signed repository is added here; an unsigned one or one with an index is
//! `hs pkg repo add`.

pub(crate) mod add;
pub(crate) mod remove;

use crate::Result;
use crate::system::Host;

/// The topic of the live state that a changed list of packages counts up.
const CHANGED_TOPIC: &str = "event:pkg.changed";

/// The typed name of the repository that a change of the list asks for.
fn check_confirm(name: &str, typed: Option<&str>) -> Result<()> {
    if typed == Some(name) {
        return Ok(());
    }
    Err(super::install::refused(
        Some("confirm.missing"),
        format!("type the name ({name}) to confirm"),
    ))
}

fn tell_the_web(job: &mut dyn crate::ops::JobContext, host: &Host) -> Result<()> {
    if let Err(error) = host.scripts().refresh_topics(&[CHANGED_TOPIC.to_string()]) {
        job.step(&format!("the web interface was not told: {error}"), None)?;
    }
    Ok(())
}
