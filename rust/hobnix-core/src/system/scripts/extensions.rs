//! The Python programs the live state asks: `hs_ext.py collector-list` (which live reads and snapshot folders the extension packages
//! that are on have) and `state-db.py topic-bump`.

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

    /// See [`super::Scripts::topic_bump`].
    pub(super) fn run_topic_bump(&self, words: &[String]) {
        let script = self.in_folder("state-db.py");
        let mut args = vec!["topic-bump"];
        args.extend(words.iter().map(String::as_str));
        // a collector that was not asked reads at its interval
        drop(self.run_with(
            self.python.as_ref(),
            "python3",
            Run {
                action: "count live topics up with state-db.py",
                script: script.as_deref(),
                args: &args,
                environment: &self.event_environment,
                streams: Streams::KeptErrors,
                time_limit: Some(Duration::from_secs(10)),
            },
        ));
    }
}
