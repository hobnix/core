//! The registry logins of the apps in Docker: `docker-registry-change.sh --internal <words>`, the shape that only this adapter uses (a
//! token goes on the input of the script, never into its words or its environment).

use super::sys_read::{NO_TIME, NOT_RUN};
use super::{BashScripts, Run, whole_text};
use crate::Secret;
use crate::system::error::SystemErrorKind;
use crate::system::process::{Stderr, Stdin, Streams};
use std::time::Duration;

/// A login test is not run here; the store and the forget are file writes, and the vault is only looked at.
const REGISTRY_TIME_LIMIT: Duration = Duration::from_mins(1);

impl BashScripts {
    /// `docker-registry-change.sh --internal <words>` with `stdin` on its input; its exit code and what it prints.
    pub(super) fn run_registry_script(
        &self,
        words: &[&str],
        stdin: Option<&Secret>,
    ) -> (i32, String) {
        let script = self.in_folder("docker-registry-change.sh");
        let mut args = vec!["--internal"];
        args.extend_from_slice(words);
        let finished = self.run(Run {
            action: "run the registry script",
            script: script.as_deref(),
            args: &args,
            environment: &self.registry_environment,
            streams: Streams::Unkept {
                stdin: stdin.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(REGISTRY_TIME_LIMIT),
        });
        match finished {
            Ok(finished) => match whole_text(&finished) {
                Some(text) => (finished.code.unwrap_or(-1), text),
                None => (NOT_RUN, String::new()),
            },
            Err(error) if *error.kind() == SystemErrorKind::TimedOut => (NO_TIME, String::new()),
            Err(_) => (NOT_RUN, String::new()),
        }
    }
}
