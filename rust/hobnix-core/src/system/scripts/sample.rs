//! The delay sample of the Live state page (`state-db.py live-sample <topic> <ms>`, #486): what the web interface says about how long
//! after `changed` the browser showed the new data. Only numbers are kept, nothing about the person.

use super::{BashScripts, EMIT_EVENT_TIME_LIMIT, Run, succeeded};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{Stderr, Stdin, Streams};

/// The longest delay a sample may name (ten minutes), as state-db.py takes it.
const MAX_SAMPLE_MS: u32 = 600_000;

/// The longest topic name of a sample.
const TOPIC_LIMIT: usize = 64;

/// True for a topic word that state-db.py takes (`[A-Za-z0-9_.@-]{1,64}`).
fn is_topic(topic: &str) -> bool {
    !topic.is_empty()
        && topic.len() <= TOPIC_LIMIT
        && topic
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.@-".contains(&byte))
}

impl BashScripts {
    pub(super) fn state_db_sample(&self, topic: &str, ms: u32) -> Result<(), SystemError> {
        const ACTION: &str = "write the delay sample with state-db.py";
        if !is_topic(topic) || ms > MAX_SAMPLE_MS {
            return Err(SystemError::new(
                SystemName::Scripts,
                ACTION,
                "a sample",
                SystemErrorKind::Refused,
            ));
        }
        let script = self.in_folder("state-db.py");
        let milliseconds = ms.to_string();
        let args = ["live-sample", topic, milliseconds.as_str()];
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
    fn a_topic_is_a_plain_word() {
        for good in [
            "disks",
            "event:x".replace(':', "_").as_str(),
            "a.b@c-d",
            &"a".repeat(64),
        ] {
            assert!(is_topic(good), "{good}");
        }
        for bad in ["", "-x y", "a b", "a/b", "a:b", &"a".repeat(65)] {
            assert!(!is_topic(bad), "{bad}");
        }
    }
}
