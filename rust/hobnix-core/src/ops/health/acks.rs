//! `health acks`: the acknowledged problems, as `hs sys health acks` prints them (`list-acks` of scripts/health-ack.sh without a terminal): id,
//! since, until, by and note, tab separated, `-` for an empty column. An acknowledgement that has ended by its time is not listed. The lines are
//! those of the script, byte for byte (tests/health-acks-rust.sh compares them). Read only.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The operation `health acks`.
pub(crate) struct HealthAcks;

/// The lines, each ended by a newline.
pub(crate) struct AckRows(String);

impl SysLines for AckRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for HealthAcks {
    type Input = NoInput;
    type Output = AckRows;

    const DECLARATION: Declaration = Declaration {
        name: "health acks",
        summary: "The problems somebody acknowledged and silenced until they clear",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<AckRows> {
        let state = host.health_state();
        let Some(text) = state.acknowledgements_text()? else {
            return Ok(AckRows(String::new()));
        };
        let now = state.now_seconds()?;
        let mut lines = String::new();
        // `awk` reads a last line without a newline too
        for line in text.split('\n') {
            let fields: Vec<&str> = line.split('\t').collect();
            let id = fields.first().copied().unwrap_or_default();
            if id.is_empty() || has_ended(fields.get(2).copied().unwrap_or_default(), now) {
                continue;
            }
            let column = |index: usize| {
                fields
                    .get(index)
                    .copied()
                    .filter(|value| !value.is_empty())
                    .unwrap_or("-")
            };
            for word in [
                id,
                "\t",
                column(1),
                "\t",
                column(2),
                "\t",
                column(3),
                "\t",
                column(4),
                "\n",
            ] {
                lines.push_str(word);
            }
        }
        Ok(AckRows(lines))
    }
}

/// `$3 ~ /^[0-9]+$/ && $3 + 0 < now`: the end is a number of seconds and it is past.
fn has_ended(until: &str, now: u64) -> bool {
    !until.is_empty()
        && until.chars().all(|character| character.is_ascii_digit())
        && until
            .parse::<u128>()
            .is_ok_and(|seconds| seconds < u128::from(now))
}
