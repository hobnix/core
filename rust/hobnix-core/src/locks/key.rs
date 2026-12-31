//! Which locks a job takes, and in which order (JR10).

use super::LockPaths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// The longest name `ilock_valid_name` accepts.
const NAME_LIMIT: usize = 63;

/// An instance name as `ilock_valid_name` (`scripts/lib/incus-targets.sh`) accepts it: `^[A-Za-z0-9][A-Za-z0-9-]{0,62}$`. In JSON it
/// is a text; reading one that breaks the rule fails.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct InstanceName(String);

impl InstanceName {
    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn is_valid(name: &str) -> bool {
        let bytes = name.as_bytes();
        bytes.len() <= NAME_LIMIT
            && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
    }
}

impl TryFrom<String> for InstanceName {
    type Error = Error;

    /// # Errors
    /// `Refused` with the text of `ilock_check_name` when the name breaks the rule; no path is built from it.
    fn try_from(name: String) -> Result<InstanceName> {
        if InstanceName::is_valid(&name) {
            return Ok(InstanceName(name));
        }
        let shown: String = name
            .chars()
            .map(|character| {
                if character.is_control() {
                    '?'
                } else {
                    character
                }
            })
            .collect();
        Err(Error::refused(format!(
            "'{shown}' is not the name of an instance."
        )))
    }
}

impl From<InstanceName> for String {
    fn from(name: InstanceName) -> String {
        name.0
    }
}

impl fmt::Display for InstanceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How the lock over all instances is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// By every holder of one instance (`flock -s`).
    Shared,
    /// By who changes all instances (`flock -x`).
    Exclusive,
}

/// The files of settings that a quick change writes, each under a lock of its own (ADR 0046 C2): the scripts that write the same file take
/// the same lock file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConfigFile {
    /// `machine.toml`, the settings of the machine (`/run/hs/lock/machine.toml`).
    MachineToml,
    /// `first-run.json`, the state of the first run and its wizard (`/run/hs/lock/first-run`).
    FirstRun,
}

impl ConfigFile {
    /// The name of the lock file, and of the resource.
    pub fn name(self) -> &'static str {
        match self {
            ConfigFile::MachineToml => "machine.toml",
            ConfigFile::FirstRun => "first-run",
        }
    }
}

/// One lock, in the order of JR10 (`Ord` derives that order: `Storage < AllInstances < Instance < Config < Packages`, names sorted by bytes). A lock
/// of a settings file is last: it is held for a moment and nothing else is taken while it is held.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LockKey {
    /// The storage lock of `bulklock.sh`, exclusive.
    Storage,
    /// The lock over all instances (`instance-all`).
    AllInstances(Mode),
    /// The lock of one instance, exclusive.
    Instance(InstanceName),
    /// The lock of one file of settings, exclusive.
    Config(ConfigFile),
    /// The lock over the installed packages (`<lock dir>/packages`), exclusive. The shell and Python commands of `hs pkg` take none.
    Packages,
}

impl LockKey {
    /// The lock file of this key.
    pub fn file(&self, paths: &LockPaths) -> PathBuf {
        match self {
            LockKey::Storage => paths.storage.clone(),
            LockKey::AllInstances(_) => paths.dir.join("instance-all"),
            LockKey::Instance(name) => paths.dir.join("instance").join(name.as_str()),
            LockKey::Config(file) => paths.dir.join(file.name()),
            LockKey::Packages => paths.dir.join("packages"),
        }
    }

    /// True when one process alone holds it, and so a label can name it.
    pub fn is_exclusive(&self) -> bool {
        !matches!(self, LockKey::AllInstances(Mode::Shared))
    }

    pub(super) fn is_instance_lock(&self) -> bool {
        !matches!(self, LockKey::Storage)
    }
}

/// The keys of one job, sorted and without doubles. An `Instance` key brings `AllInstances(Shared)` with it (N1);
/// `AllInstances(Exclusive)` drops every `Instance` key (who holds all needs no other, ilock.sh header).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockSet(Vec<LockKey>);

impl LockSet {
    /// The set of these keys.
    pub fn new(keys: impl IntoIterator<Item = LockKey>) -> LockSet {
        let mut keys: Vec<LockKey> = keys.into_iter().collect();
        if keys.contains(&LockKey::AllInstances(Mode::Exclusive)) {
            keys.retain(|key| {
                !matches!(
                    key,
                    LockKey::Instance(_) | LockKey::AllInstances(Mode::Shared)
                )
            });
        } else if keys.iter().any(|key| matches!(key, LockKey::Instance(_))) {
            keys.push(LockKey::AllInstances(Mode::Shared));
        }
        keys.sort();
        keys.dedup();
        LockSet(keys)
    }

    /// The keys in the order they are taken.
    pub fn keys(&self) -> &[LockKey] {
        &self.0
    }
}
