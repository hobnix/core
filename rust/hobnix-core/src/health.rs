//! The checks of the health check (ADR 0044 H1): one hand-written list, each check a read of the host that gives the problems it finds.
//! Each check is what one area of scripts/health-check.sh does, with the same keys and the same English texts, in the same order. A problem
//! has a stable key (`<area>:<what>[:<target>]`, never translated) and the text a person reads. Nothing is sent and nothing is written here;
//! the ones the script reports are the ones that are listed here once every area is ported.

mod capacity;
mod certificate;
pub(crate) use certificate::seconds_of as certificate_seconds;
mod devices;
mod disks;
mod drift;
mod dry_run;
mod files;
mod listing;
mod mitigation;
mod next;
mod notifications;
mod record;
mod report;
mod shares;
mod space;
mod storage;

use crate::Result;
use crate::system::Host;

/// One problem: its key and the text a person reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// `<area>:<what>[:<target>]`, without numbers that change all the time.
    pub key: String,
    /// The English text with the next step; never translated.
    pub text: String,
}

impl Problem {
    pub(crate) fn new(key: impl Into<String>, text: impl Into<String>) -> Problem {
        Problem {
            key: key.into(),
            text: text.into(),
        }
    }
}

/// One check: what it looks at, and the function that gives its problems. `now` is the time the check counts from.
#[derive(Debug)]
pub struct Check {
    /// The area, as the comment of the area in scripts/health-check.sh calls it.
    pub area: &'static str,
    /// Runs the check.
    pub run: fn(&Host, i64) -> Result<Vec<Problem>>,
}

/// Every check, in the order of the script.
const CHECKS: &[Check] = &[
    Check {
        area: "zfs-pools",
        run: storage::zfs,
    },
    Check {
        area: "snapraid",
        run: storage::bulk,
    },
    Check {
        area: "disks",
        run: disks::disks,
    },
    Check {
        area: "selftest",
        run: files::selftest,
    },
    Check {
        area: "space",
        run: space::space,
    },
    Check {
        area: "detached",
        run: files::detached,
    },
    Check {
        area: "recovering",
        run: files::recovering,
    },
    Check {
        area: "services",
        run: devices::services,
    },
    Check {
        area: "temp-disks",
        run: devices::temp_disks,
    },
    Check {
        area: "storage-locked",
        run: files::storage_locked,
    },
    Check {
        area: "backup",
        run: files::backup,
    },
    Check {
        area: "ups",
        run: devices::ups,
    },
    Check {
        area: "certificate",
        run: certificate::certificate,
    },
    Check {
        area: "shares",
        run: shares::shares_open,
    },
    Check {
        area: "drift",
        run: drift::drift,
    },
    Check {
        area: "expiry",
        run: devices::expiry,
    },
    Check {
        area: "capacity",
        run: capacity::capacity,
    },
    Check {
        area: "notifications",
        run: notifications::notifications,
    },
    Check {
        area: "mitigation",
        run: mitigation::mitigation,
    },
];

/// Every check, in the order of the script.
#[must_use]
pub fn checks() -> &'static [Check] {
    CHECKS
}

/// The problems of every check that is ported, in the order of the script.
///
/// # Errors
/// What a check cannot read.
pub fn problems(host: &Host) -> Result<Vec<Problem>> {
    let now = host.health_state().check_seconds()?;
    let mut found = Vec::new();
    for check in checks() {
        found.extend((check.run)(host, now)?);
    }
    Ok(found)
}

/// One line of `health-check.sh --list` as the change scripts read it: the key, the text and whether it is acknowledged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The key of the problem.
    pub key: String,
    /// What it says.
    pub text: String,
    /// Whether an acknowledgement silences it now.
    pub is_acked: bool,
}

/// The problems and their acknowledgements as `health-check.sh --list` lists them, without the record that a list run leaves (a plan only
/// reads).
///
/// # Errors
/// What a check cannot read.
pub fn listed(host: &Host) -> Result<Vec<Listed>> {
    let found = problems(host)?;
    let now = host.health_state().check_seconds()?;
    listing::listed(host, &found, now)
}

/// Whether an acknowledgement of `key` is in force at `now` (`is_acked` of scripts/health-ack.sh): a row of the list with that key whose end,
/// when it has one, is not past.
///
/// # Errors
/// What the list cannot be read.
pub fn is_acked(host: &Host, key: &str, now: i64) -> Result<bool> {
    let Some(text) = host.health_state().acknowledgements_text()? else {
        return Ok(false);
    };
    Ok(listing::is_acked(&text, key, now))
}

/// The lines of `scripts/health.sh next`: each problem that is not acknowledged with the command that helps. As the script's
/// `health-check.sh --dry-run` does, the run leaves its record (the file of the times, the events, the channels told that are forgotten).
///
/// # Errors
/// What a check cannot read.
pub fn next_lines(host: &Host) -> Result<String> {
    let found = problems(host)?;
    let now = host.health_state().check_seconds()?;
    let open: Vec<bool> = listing::listed(host, &found, now)?
        .iter()
        .map(|row| !row.is_acked)
        .collect();
    record::record_run(host, &found, now)?;
    let texts: Vec<&str> = found
        .iter()
        .zip(open)
        .filter(|(_, is_open)| *is_open)
        .map(|(problem, _)| problem.text.as_str())
        .collect();
    Ok(next::lines(&texts))
}

pub use dry_run::DryRun;
pub use report::{ReportRun, report};

/// What `scripts/health-check.sh --dry-run` says: the open problems, the acknowledged ones, and the message that would go. As the script
/// does, the run leaves its record first (the file of the times, the events, the channels told that are forgotten). Nothing is sent.
///
/// # Errors
/// What a check cannot read.
pub fn dry_run(host: &Host) -> Result<DryRun> {
    let found = problems(host)?;
    let now = host.health_state().check_seconds()?;
    let is_acked: Vec<bool> = listing::listed(host, &found, now)?
        .iter()
        .map(|row| row.is_acked)
        .collect();
    record::record_run(host, &found, now)?;
    let open = is_acked.iter().filter(|acked| !**acked).count();
    host.health_state().write_metrics(open, now)?;
    dry_run::run(host, &found, &is_acked, now)
}

/// The lines of `scripts/health-check.sh --info`: the info rows of the health checks of the packages that are on (package, check id, title,
/// message), which are no problems. Nothing is counted, sent or written.
///
/// # Errors
/// None today.
pub fn info_lines(host: &Host) -> Result<String> {
    Ok(host
        .disk_reads()
        .print(crate::system::DiskRead::PackageInfo)?)
}

/// The lines of `scripts/health-check.sh --list`: every problem with its acknowledgement, since when it is open and the channels told. As
/// the script does, the run first leaves its record (the file of the times, the events of new and resolved problems, the channels told that
/// are forgotten) where the file of the times can be written, and the lines say since when the problems were open before this run.
///
/// # Errors
/// What a check cannot read.
pub fn list_lines(host: &Host) -> Result<String> {
    let found = problems(host)?;
    let now = host.health_state().check_seconds()?;
    let lines = listing::list_lines(host, &found, now)?;
    record::record_run(host, &found, now)?;
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_areas_are_unique() {
        let all = checks();
        let areas: HashSet<_> = all.iter().map(|check| check.area).collect();
        assert_eq!(areas.len(), all.len());
    }
}
