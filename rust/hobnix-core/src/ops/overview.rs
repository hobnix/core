//! `overview`: the facts the Overview of the web interface shows, one per line, tab separated, as `hs sys status` prints them
//! (scripts/overview-status.sh), byte for byte (tests/overview-rust.sh compares them). Read only: the sources are started side by side, as the
//! script does, and the lines come in its fixed order. A source that cannot be read leaves its line out.

mod facts;

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::pools::has_snapraid;
use crate::system::{Host, StatusRead};
use std::thread;

#[cfg(test)]
mod tests;

/// The operation `overview`.
pub(crate) struct OverviewStatus;

/// The lines, each ended by a newline.
pub(crate) struct OverviewRows(String);

impl SysLines for OverviewRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// What the sources printed.
struct Sources {
    encryption: String,
    jobs: String,
    cache: String,
    verdicts: String,
    instances: Option<(usize, usize)>,
    disks: String,
}

/// Starts the sources side by side and waits for all of them.
fn gather(host: &Host) -> Sources {
    let reads = host.status_reads();
    let print = |read: StatusRead| reads.print(read).unwrap_or_default();
    thread::scope(|scope| {
        let encryption = scope.spawn(|| print(StatusRead::Encryption));
        let jobs = scope.spawn(|| print(StatusRead::Jobs));
        let cache = scope.spawn(|| print(StatusRead::Cache));
        let verdicts = scope.spawn(|| print(StatusRead::DiskVerdicts));
        let instances = scope.spawn(|| {
            host.incus().instances().ok().map(|all| {
                let running = all
                    .iter()
                    .filter(|instance| instance.status.as_deref() == Some("Running"))
                    .count();
                (running, all.len())
            })
        });
        let disks = scope.spawn(|| print(StatusRead::Disks));
        Sources {
            encryption: encryption.join().unwrap_or_default(),
            jobs: jobs.join().unwrap_or_default(),
            cache: cache.join().unwrap_or_default(),
            verdicts: verdicts.join().unwrap_or_default(),
            instances: instances.join().unwrap_or_default(),
            disks: disks.join().unwrap_or_default(),
        }
    })
}

/// The version of this server: `git describe`, else the version an install without network kept, else `-`.
fn version(host: &Host) -> Result<String> {
    let described = host.git().describe().ok().flatten().unwrap_or_default();
    let text = if described.is_empty() {
        host.status_reads().kept_version()?.unwrap_or_default()
    } else {
        described
    };
    Ok(facts::version(&text))
}

impl Read for OverviewStatus {
    type Input = NoInput;
    type Output = OverviewRows;

    const DECLARATION: Declaration = Declaration {
        name: "overview",
        summary: "The facts the Overview shows: backup age, encryption, timers, cache, disks, instances, version",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<OverviewRows> {
        let reads = host.status_reads();
        let now = i64::try_from(host.health_state().now_seconds()?).unwrap_or(i64::MAX);
        let sources = gather(host);
        let mut lines = String::new();
        if let Some(text) = reads.backup_state_text()? {
            lines.push_str(&facts::backup(&text, now));
        }
        if let Some(word) = facts::encryption(&sources.encryption, reads.is_locked_marker_there()?)
        {
            lines.push_str(&["encryption", word].join("\t"));
            lines.push('\n');
        }
        // without a parity disk the units skip their run, so their last result would still read ok
        let no_parity = has_snapraid(host)? && !reads.has_parity_line()?;
        lines.push_str(&facts::jobs(&sources.jobs, no_parity));
        lines.extend(facts::cache(&sources.cache));
        lines.extend(facts::smart(&sources.verdicts));
        if let Some((running, all)) = sources.instances.filter(|(_, all)| *all > 0) {
            lines.push_str(&["instances", &running.to_string(), &all.to_string()].join("\t"));
            lines.push('\n');
        }
        lines.extend(facts::hottest(&sources.disks));
        lines.push_str(&facts::event(&reads.print(StatusRead::LastDiskEvent)?));
        lines.push_str(&version(host)?);
        Ok(OverviewRows(lines))
    }
}
