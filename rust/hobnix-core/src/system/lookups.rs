//! The lists of names behind the completion of `hs` (ADR 0036 SA2, SA6): the pools, the instances, the Samba users and groups, and the disks.
//! They are what `values_of` of scripts/lib/hs.sh asks `zpool`, `incus`, `wbinfo`, `pdbedit` and `getent` for. A program that is not there is a
//! `NotFound` error, and the completion that asks makes it an empty list: a completion that finds no name is a completion without names.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::time::Duration;

/// A lookup is a read: it has a time limit.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// A list longer than this is cut: no name list of a home server comes near it.
const OUTPUT_LIMIT: usize = 1 << 20;
/// The disks a name list leaves out (`-part3`) and the world wide names.
const DISK_DIRECTORY: &str = "/dev/disk/by-id";

/// The lists of names.
pub trait Lookups: fmt::Debug + Send + Sync {
    /// Read. The names of the ZFS pools (`zpool list -H -o name`), with `bulk` and `fast`, sorted, without repeats.
    ///
    /// # Errors
    /// `NotFound` when the program cannot be started, `TimedOut`.
    fn pools(&self) -> Result<Vec<String>, SystemError>;

    /// Read. The names of the instances, in the order of `incus list -f csv -c n`.
    ///
    /// # Errors
    /// As [`Lookups::pools`].
    fn instance_names(&self) -> Result<Vec<String>, SystemError>;

    /// Read. The Samba users: `wbinfo -u` without the domain when `domain` is set, else `pdbedit -L`.
    ///
    /// # Errors
    /// As [`Lookups::pools`].
    fn users(&self, domain: bool) -> Result<Vec<String>, SystemError>;

    /// Read. The groups: `wbinfo -g` without the domain when `domain` is set, else the groups of `getent group` with an id of 2000 to 2999.
    ///
    /// # Errors
    /// As [`Lookups::pools`].
    fn groups(&self, domain: bool) -> Result<Vec<String>, SystemError>;

    /// Read. The names in `/dev/disk/by-id`, without partitions and world wide names.
    ///
    /// # Errors
    /// `NotFound` when the folder is not there.
    fn disk_ids(&self) -> Result<Vec<String>, SystemError>;
}

/// The lines of a program's output, without empty ones.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// `sed 's/^.*\\//'`: what follows the last backslash, the domain left out.
fn without_domain(name: &str) -> &str {
    name.rsplit_once('\\').map_or(name, |(_, rest)| rest)
}

/// `cut -d: -f1`.
fn first_field(line: &str) -> &str {
    line.split(':').next().unwrap_or_default()
}

/// The groups of `getent group` lines whose id is 2000 to 2999.
fn shared_groups(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let id: u64 = fields.nth(1)?.parse().ok()?;
            (2000..=2999).contains(&id).then(|| name.to_string())
        })
        .collect()
}

/// `ls /dev/disk/by-id | grep -v -- "-part[0-9]*$\|^wwn-"`.
fn is_listed_disk(name: &str) -> bool {
    let is_partition = name
        .rsplit_once("-part")
        .is_some_and(|(_, digits)| digits.chars().all(|character| character.is_ascii_digit()));
    !is_partition && !name.starts_with("wwn-")
}

/// The [`Lookups`] of this machine: the programs it asks.
#[derive(Debug)]
pub(crate) struct LookupTool {
    zpool: Option<Program>,
    incus: Option<Program>,
    wbinfo: Option<Program>,
    pdbedit: Option<Program>,
    getent: Option<Program>,
    search_path: OsString,
}

impl LookupTool {
    pub(crate) fn new(config: &Config) -> LookupTool {
        LookupTool {
            zpool: config.program("zpool"),
            incus: config.program(config.incus_name()),
            wbinfo: config.program("wbinfo"),
            pdbedit: config.program("pdbedit"),
            getent: config.program("getent"),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// What the program printed, whatever its exit code says (a program that fails prints what it prints). `NotFound` when it is not there.
    fn printed(
        &self,
        program: Option<&Program>,
        name: &str,
        args: &[&str],
    ) -> Result<String, SystemError> {
        let Some(program) = program else {
            return Err(SystemError::new(
                SystemName::Lookup,
                "run",
                name,
                SystemErrorKind::NotFound,
            ));
        };
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Lookup, "run", name)?;
        Ok(String::from_utf8_lossy(&finished.stdout).into_owned())
    }
}

impl Lookups for LookupTool {
    fn pools(&self) -> Result<Vec<String>, SystemError> {
        let printed = self.printed(self.zpool.as_ref(), "zpool", &["list", "-H", "-o", "name"]);
        let mut names = printed.map(|text| lines(&text)).unwrap_or_default();
        names.extend(["bulk".to_string(), "fast".to_string()]);
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn instance_names(&self) -> Result<Vec<String>, SystemError> {
        self.printed(
            self.incus.as_ref(),
            "incus",
            &["list", "-f", "csv", "-c", "n"],
        )
        .map(|text| lines(&text))
    }

    fn users(&self, domain: bool) -> Result<Vec<String>, SystemError> {
        if domain {
            let text = self.printed(self.wbinfo.as_ref(), "wbinfo", &["-u"])?;
            Ok(lines(&text)
                .iter()
                .map(|name| without_domain(name).to_string())
                .collect())
        } else {
            let text = self.printed(self.pdbedit.as_ref(), "pdbedit", &["-L"])?;
            Ok(lines(&text)
                .iter()
                .map(|line| first_field(line).to_string())
                .collect())
        }
    }

    fn groups(&self, domain: bool) -> Result<Vec<String>, SystemError> {
        if domain {
            let text = self.printed(self.wbinfo.as_ref(), "wbinfo", &["-g"])?;
            Ok(lines(&text)
                .iter()
                .map(|name| without_domain(name).to_string())
                .collect())
        } else {
            let text = self.printed(self.getent.as_ref(), "getent", &["group"])?;
            Ok(shared_groups(&text))
        }
    }

    fn disk_ids(&self) -> Result<Vec<String>, SystemError> {
        let entries = std::fs::read_dir(DISK_DIRECTORY).map_err(|error| {
            SystemError::new(
                SystemName::Lookup,
                "read",
                DISK_DIRECTORY,
                SystemErrorKind::NotFound,
            )
            .because(error)
        })?;
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.starts_with('.') && is_listed_disk(name))
            .collect();
        names.sort();
        Ok(names)
    }
}

#[cfg(test)]
mod tests;
