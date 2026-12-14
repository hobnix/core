//! `logs units` and `logs show`: the journal of the server, filtered by unit, level and time. The lines are those of scripts/logs.sh,
//! byte for byte (tests/logs-rust.sh compares them). `logs follow` stays in that script: it is a stream, not a read.

use crate::ops::{Caller, Declaration, Field, FieldKind, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, SystemErrorKind};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// The lines of the journal, or of the list of units; each ended by a newline.
pub(crate) struct Text(String);

impl SysLines for Text {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The operation `logs units`.
pub(crate) struct LogsUnits;

/// What the journal can be filtered by: the key and its label, in the order of `logs.sh units`.
const UNITS: [(&str, &str); 7] = [
    ("all", "Everything"),
    ("jobs", "The hs jobs (backup, sync, health check ...)"),
    ("incus", "Incus (the instances)"),
    ("samba", "Samba (the shares)"),
    ("ssh", "SSH logins"),
    ("zfs", "ZFS (pools, the event daemon)"),
    ("kernel", "The kernel (disks, network, drivers)"),
];

impl Read for LogsUnits {
    type Input = NoInput;
    type Output = Text;

    const DECLARATION: Declaration = Declaration {
        name: "logs units",
        summary: "What the journal can be filtered by",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, _host: &Host) -> Result<Text> {
        let rows = UNITS.map(|(key, label)| format!("{key}\t{label}\n"));
        Ok(Text(rows.concat()))
    }
}

/// The operation `logs show`.
pub(crate) struct LogsShow;

/// What to show. Every field is text, as the command line gives it: the checks and their words are those of the script.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShowInput {
    /// One of the keys of `logs units`; `all` when missing.
    #[serde(default)]
    pub(crate) unit: Option<String>,
    /// `err`, `warning` or `info`; `info` when missing.
    #[serde(default)]
    pub(crate) level: Option<String>,
    /// `1h`, `today` or `boot`; `today` when missing.
    #[serde(default)]
    pub(crate) since: Option<String>,
    /// How many lines, at most 2000; 300 when missing.
    #[serde(default)]
    pub(crate) lines: Option<String>,
}

const DEFAULT_LINES: &str = "300";
const MOST_LINES: u32 = 2000;

impl Read for LogsShow {
    type Input = ShowInput;
    type Output = Text;

    const DECLARATION: Declaration = Declaration {
        name: "logs show",
        summary: "The last lines of the journal, oldest first",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "unit",
            kind: FieldKind::Text,
            help: "One of the keys of logs units (default all)",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "level",
            kind: FieldKind::Text,
            help: "err, warning or info (default info)",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "since",
            kind: FieldKind::Text,
            help: "1h, today or boot (default today)",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "lines",
            kind: FieldKind::Text,
            help: "How many lines, at most 2000 (default 300)",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &ShowInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ShowInput, host: &Host) -> Result<Text> {
        let arguments = arguments(input)?;
        // a journalctl that is not there prints nothing: the script ends well with no line
        let printed = match host.journal().printed(&arguments) {
            Ok(text) => text,
            Err(error) if matches!(error.kind(), SystemErrorKind::NotFound) => String::new(),
            Err(error) => return Err(error.into()),
        };
        Ok(Text(without_markers(&printed)))
    }
}

/// The arguments of `journalctl`, in the order of the script: unit, level, time, count.
fn arguments(input: &ShowInput) -> Result<Vec<String>> {
    let lines = count(input.lines.as_deref().unwrap_or(DEFAULT_LINES))?;
    let mut arguments: Vec<String> = Vec::new();
    match input.unit.as_deref().unwrap_or("all") {
        "all" => {}
        "jobs" => arguments.extend(["-u", "hs-*"].map(String::from)),
        "incus" => arguments.extend(["-u", "incus", "-u", "incus-*"].map(String::from)),
        "samba" => arguments.extend(["-u", "samba-*"].map(String::from)),
        "ssh" => arguments.extend(["-u", "sshd"].map(String::from)),
        "zfs" => arguments.extend(["-u", "zfs-*", "-u", "zfs-zed"].map(String::from)),
        "kernel" => arguments.push("-k".to_string()),
        other => {
            return Err(Error::refused(format!(
                "unknown unit '{other}' (see: hs sys logs units)"
            )));
        }
    }
    match input.level.as_deref().unwrap_or("info") {
        "err" => arguments.extend(["-p", "err"].map(String::from)),
        "warning" => arguments.extend(["-p", "warning"].map(String::from)),
        "info" => {}
        _ => return Err(Error::refused("--level is err, warning or info")),
    }
    match input.since.as_deref().unwrap_or("today") {
        "1h" => arguments.extend(["--since", "1 hour ago"].map(String::from)),
        "today" => arguments.extend(["--since", "today"].map(String::from)),
        "boot" => arguments.push("-b".to_string()),
        _ => return Err(Error::refused("--since is 1h, today or boot")),
    }
    arguments.extend(["-n", lines.as_str(), "--no-pager", "-o", "short-iso"].map(String::from));
    Ok(arguments)
}

/// The count as the script passes it on: digits only; 0 is 1, more than 2000 is 2000, anything between stays as it was written
/// (`007` is passed as `007`).
fn count(text: &str) -> Result<String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::refused("--lines is a number"));
    }
    let significant = text.trim_start_matches('0');
    // five digits are always more than the most; the number of digits is checked first, so no length can overflow
    let number: u32 = if significant.len() > 4 {
        u32::MAX
    } else {
        significant.parse().unwrap_or(0)
    };
    Ok(match number {
        0 => "1".to_string(),
        1..=MOST_LINES => text.to_string(),
        _ => MOST_LINES.to_string(),
    })
}

/// `grep -v '^-- '`: the lines `journalctl` writes for a boot (`-- Boot abc --`) are not journal lines. Every kept line ends with a newline.
fn without_markers(printed: &str) -> String {
    let mut kept = String::new();
    for line in printed
        .split_terminator('\n')
        .filter(|line| !line.starts_with("-- "))
    {
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}
