//! The leases of the open event streams (`state-db.py demand-put <topic>...`, docs/PLAN-live-interface.md D14): the topics that open pages
//! want, so that the collector reads them at their busy pace. A lease holds 30 seconds; the daemon renews it every 10 while a stream is open.

use super::{BashScripts, EMIT_EVENT_TIME_LIMIT, Run, succeeded};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{Stderr, Stdin, Streams};

/// The most topics one call leases (`MAX_STREAM_TOPICS` of web-serve.py).
pub(super) const MAX_TOPICS: usize = 256;

/// The longest topic word: a name, `<topic>` or `<topic>:<arg>`.
const TOPIC_LIMIT: usize = 128;

/// True for a lease word state-db.py takes: `*` (every topic) or `[A-Za-z0-9][A-Za-z0-9_.:@=-]{0,127}`.
fn is_topic(topic: &str) -> bool {
    topic == "*"
        || (topic.len() <= TOPIC_LIMIT
            && topic
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_alphanumeric())
            && topic
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.:@=-".contains(&byte)))
}

impl BashScripts {
    pub(super) fn state_db_demand(&self, topics: &[String]) -> Result<(), SystemError> {
        const ACTION: &str = "lease the topics with state-db.py";
        if topics.is_empty() {
            return Ok(());
        }
        if topics.len() > MAX_TOPICS || !topics.iter().all(|topic| is_topic(topic)) {
            return Err(SystemError::new(
                SystemName::Scripts,
                ACTION,
                "the topics",
                SystemErrorKind::Refused,
            ));
        }
        let script = self.in_folder("state-db.py");
        let mut args = vec!["demand-put"];
        args.extend(topics.iter().map(String::as_str));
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
        succeeded(&finished, ACTION, "state-db.py")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_word_is_a_topic_or_the_star() {
        for good in ["*", "disks", "a.b:c@d=e-f_g", &"a".repeat(128)] {
            assert!(is_topic(good), "{good}");
        }
        for bad in ["", "-x", "a b", "a/b", "_a", &"a".repeat(129)] {
            assert!(!is_topic(bad), "{bad}");
        }
    }
}
