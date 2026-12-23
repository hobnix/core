//! `docker logs`: the Compose log of one app as `hs sys docker logs <app> [lines]` prints it (`--logs` of scripts/docker.sh): the last lines of
//! `docker compose -p <app> logs --no-color --timestamps`, as Docker writes them. The app must be one of `docker list`. An app that is not valid or
//! not there, a number of lines outside 1 to 2000, Docker off or stopped, or a log that cannot be read is refused with exit code 1 and no output.
//! Read only.

use super::{app_rows, running_container};
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The log call is stopped after this (`timeout 10`).
const LIMIT: Duration = Duration::from_secs(10);
/// The lines when the caller names none.
const DEFAULT_LINES: &str = "200";
/// The most lines one call gives.
const MOST_LINES: u64 = 2000;

/// The operation `docker logs`.
pub(crate) struct DockerLogs;

/// Which app and how many lines.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LogsInput {
    /// The app (the compose project).
    pub(crate) app: String,
    /// How many of the last lines, as the caller wrote it; 200 when none.
    #[serde(default)]
    pub(crate) lines: Option<String>,
}

/// The log, as Docker wrote it.
pub(crate) struct LogLines(String);

impl SysLines for LogLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for DockerLogs {
    type Input = LogsInput;
    type Output = LogLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker logs",
        summary: "The Compose log of one app in Docker",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "app",
            kind: FieldKind::Text,
            help: "The app (compose project)",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "lines",
            kind: FieldKind::Text,
            help: "How many of the last lines (1 to 2000, 200 by default)",
            is_required: false,
            is_positional: true,
        },
    ];

    fn targets(_input: &LogsInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &LogsInput, host: &Host) -> Result<LogLines> {
        // `${2:-200}`: an empty word is none too
        let lines = input
            .lines
            .as_deref()
            .filter(|text| !text.is_empty())
            .unwrap_or(DEFAULT_LINES);
        if !is_app_name(&input.app) || !is_line_count(lines) {
            return Err(refused());
        }
        let container = running_container(host).ok_or_else(refused)?;
        let is_child = app_rows(host)?
            .lines()
            .any(|row| row.split('\t').next() == Some(input.app.as_str()));
        if !is_child {
            return Err(refused());
        }
        let command = [
            "docker",
            "compose",
            "-p",
            &input.app,
            "logs",
            "--no-color",
            "--tail",
            lines,
            "--timestamps",
        ];
        let log = host
            .incus()
            .exec_within(&container, &command, LIMIT)
            .map_err(|error| Error::refused(format!("the log cannot be read: {error}")))?;
        Ok(LogLines(log))
    }
}

fn refused() -> Error {
    Error::refused("the log cannot be read")
}

/// `^[a-z0-9][a-z0-9_-]{0,40}$`.
fn is_app_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let valid = |byte: &u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-');
    matches!(bytes.first(), Some(b'a'..=b'z' | b'0'..=b'9'))
        && bytes.len() <= 41
        && bytes.iter().all(valid)
}

/// Digits only, from 1 to 2000 (leading zeros are fine; a number too large for the test is none).
fn is_line_count(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text
            .parse::<u64>()
            .is_ok_and(|count| (1..=MOST_LINES).contains(&count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_name_is_lower_case_words_of_at_most_41_characters() {
        assert!(is_app_name("web"));
        assert!(is_app_name("a_b-c9"));
        assert!(is_app_name(&"a".repeat(41)));
        assert!(!is_app_name(&"a".repeat(42)));
        assert!(!is_app_name(""));
        assert!(!is_app_name("-a"));
        assert!(!is_app_name("A"));
        assert!(!is_app_name("a b"));
    }

    #[test]
    fn a_line_count_is_one_to_2000() {
        assert!(is_line_count("1"));
        assert!(is_line_count("2000"));
        assert!(is_line_count("0100"));
        assert!(!is_line_count("0"));
        assert!(!is_line_count("2001"));
        assert!(!is_line_count("-1"));
        assert!(!is_line_count("1e3"));
        assert!(!is_line_count(""));
        assert!(!is_line_count("99999999999999999999999"));
    }
}
