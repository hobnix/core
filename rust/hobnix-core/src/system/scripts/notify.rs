//! The push messages of notify.sh and the spool folders of the event notifier (`event-notify.sh --spools`).

use super::contract::Push;
use super::{BashScripts, Run, succeeded, whole_text};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{Stderr, Stdin, Streams};
use std::time::Duration;

/// notify.sh sends at once or holds the message for the quiet hours; a provider that does not answer is cut off here.
const NOTIFY_TIME_LIMIT: Duration = Duration::from_mins(1);
/// A push of the event notifier waits as long as event-notify.py let it.
const PUSH_TIME_LIMIT: Duration = Duration::from_mins(3);
/// lib/sharepath.sh reads machine.toml and the pools.
const SPOOLS_TIME_LIMIT: Duration = Duration::from_secs(30);

impl BashScripts {
    pub(super) fn send_notify(
        &self,
        category: &str,
        title: &str,
        message: &str,
    ) -> Result<(), SystemError> {
        self.send(&["--category", category, title, message], NOTIFY_TIME_LIMIT)
    }

    /// `notify.sh --category C [--payload-file F] TITLE MESSAGE [PRIORITY]`, the words of event-notify.py.
    pub(super) fn send_push(&self, push: &Push) -> Result<(), SystemError> {
        let payload = push
            .payload_file
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned());
        let mut args = vec!["--category", push.category.as_str()];
        if let Some(path) = payload.as_deref() {
            args.extend(["--payload-file", path]);
        }
        args.extend([push.title.as_str(), push.message.as_str()]);
        if let Some(priority) = push.priority.as_deref() {
            args.push(priority);
        }
        self.send(&args, PUSH_TIME_LIMIT)
    }

    fn send(&self, args: &[&str], time_limit: Duration) -> Result<(), SystemError> {
        const ACTION: &str = "send the push with";
        let script = self.in_folder("notify.sh");
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args,
            environment: &self.notify_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(time_limit),
        })?;
        // the object is the script, never the message
        succeeded(&finished, ACTION, "notify.sh")
    }

    /// The folders `event-notify.sh --spools` names, one per line.
    pub(super) fn spool_folders(&self) -> Result<Vec<String>, SystemError> {
        const ACTION: &str = "find the event spools with";
        let script = self.in_folder("event-notify.sh");
        let finished = self.run(Run {
            action: ACTION,
            script: script.as_deref(),
            args: &["--spools"],
            environment: &self.spool_environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(SPOOLS_TIME_LIMIT),
        })?;
        succeeded(&finished, ACTION, "event-notify.sh")?;
        let text = whole_text(&finished).ok_or_else(|| {
            SystemError::new(
                SystemName::Scripts,
                ACTION,
                "event-notify.sh",
                SystemErrorKind::Unparsable,
            )
        })?;
        Ok(text
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }
}
