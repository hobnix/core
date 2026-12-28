//! `hs_ext.py collector-list` for the live collector: which live reads and snapshot folders the extension packages that are on have.

use super::super::process::Streams;
use super::BashScripts;
use super::run::Run;
use std::time::Duration;

/// Reading and checking the manifests of the packages takes a second or two at most.
const TIME_LIMIT: Duration = Duration::from_secs(30);

impl BashScripts {
    /// See [`super::Scripts::extension_list`].
    pub(super) fn run_extension_list(&self) -> Option<String> {
        let script = self.in_folder("hs_ext.py");
        let finished = self
            .run_with(
                self.python.as_ref(),
                "python3",
                Run {
                    action: "list the extension packages for the live collector",
                    script: script.as_deref(),
                    args: &["collector-list"],
                    environment: &self.extension_environment,
                    streams: Streams::KeptErrors,
                    time_limit: Some(TIME_LIMIT),
                },
            )
            .ok()?;
        if finished.code != Some(0) {
            return None;
        }
        String::from_utf8(finished.stdout).ok()
    }
}
