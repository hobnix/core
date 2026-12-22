//! The push messages of notify.sh, and of the event notifier the spool folders (`event-notify.sh --spools`) and the write of a spool
//! event (`state-db.py emit`).

use super::contract::Push;
use super::sys_read::{NO_TIME, NOT_RUN};
use super::{BashScripts, EMIT_EVENT_TIME_LIMIT, Run, succeeded, whole_text};
use crate::Secret;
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
    /// `notify-channel.sh <words>` with the secret on its input; its answer as the web interface gets it (the error output is joined to
    /// the output by the script's own `2>&1` in `notify-change.sh`; here only what it prints is kept).
    pub(super) fn run_channel_script(
        &self,
        words: &[&str],
        stdin: Option<&Secret>,
    ) -> (i32, String) {
        let script = self.in_folder("notify-channel.sh");
        let finished = self.run(Run {
            action: "run the channel script",
            script: script.as_deref(),
            args: words,
            environment: &self.channel_environment,
            streams: Streams::Unkept {
                stdin: stdin.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(NOTIFY_TIME_LIMIT),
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

    /// `state-db.py emit KIND SUBJECT TEXT [--payload P]` with Python, as event-notify.py ran it: its exit code counts.
    pub(super) fn state_db_emit(
        &self,
        kind: &str,
        subject: &str,
        text: &str,
        payload: Option<&str>,
    ) -> Result<(), SystemError> {
        const ACTION: &str = "write the event with state-db.py";
        let script = self.in_folder("state-db.py");
        let mut args = vec!["emit", kind, subject, text];
        if let Some(payload) = payload {
            args.extend(["--payload", payload]);
        }
        let finished = self.run_with(
            self.python.as_ref(),
            "python3",
            Run {
                action: ACTION,
                script: script.as_deref(),
                args: &args,
                environment: &self.event_environment,
                streams: Streams::Unkept {
                    stdin: Stdin::Closed,
                    stderr: Stderr::Dropped,
                },
                time_limit: Some(EMIT_EVENT_TIME_LIMIT),
            },
        )?;
        succeeded(&finished, ACTION, kind)
    }
}
