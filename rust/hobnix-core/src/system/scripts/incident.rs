//! The alert line of a storage incident for the push message of the health check.

use super::{BashScripts, Run, whole_text};
use crate::system::process::{Stderr, Stdin, Streams};
use std::time::Duration;

/// How long the alert line of a storage incident may take.
const INCIDENT_ALERT_TIME_LIMIT: Duration = Duration::from_secs(30);

impl BashScripts {
    /// `storage-incident.sh --alert-line` (or the script `HS_STORAGE_INCIDENT` names): what it prints without its trailing newlines, as
    /// `$(... 2>/dev/null || true)` keeps it; every way of not getting a line is no line.
    pub(super) fn run_incident_alert_line(&self) -> String {
        let script = self
            .incident_script
            .clone()
            .or_else(|| self.in_folder("storage-incident.sh"));
        let finished = self.run(Run {
            action: "read the alert line of the storage incident with",
            script: script.as_deref(),
            args: &["--alert-line"],
            environment: &self.incident_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(INCIDENT_ALERT_TIME_LIMIT),
        });
        finished
            .ok()
            .and_then(|finished| whole_text(&finished))
            .map(|text| text.trim_end_matches('\n').to_string())
            .unwrap_or_default()
    }
}
