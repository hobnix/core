//! The storage pools Incus knows (ADR 0036 SA9; scripts/ct-pools.sh): their name, driver and source folder, and the space each says it
//! has. Read only: two kinds of question to the client's API, `/1.0/storage-pools?recursion=1` and `/1.0/storage-pools/<name>/resources`.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use serde_json::Value;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::time::Duration;

/// A slow Incus is not waited for longer than the web server waits for the read.
const TIME_LIMIT: Duration = Duration::from_secs(25);
const OUTPUT_LIMIT: usize = 4 << 20;

/// One pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePool {
    /// The name.
    pub name: String,
    /// The driver, such as `zfs`, `dir` or `btrfs`.
    pub driver: String,
    /// `config.source`; None when the pool has none.
    pub source: Option<String>,
    /// The size in bytes the pool says it has; None when Incus cannot say.
    pub total: Option<i64>,
    /// The bytes in use; None when Incus cannot say.
    pub used: Option<i64>,
}

/// The storage pools of Incus.
pub trait StoragePools: fmt::Debug + Send + Sync {
    /// Read. Every pool in the order Incus lists them, with its space.
    ///
    /// # Errors
    /// `NotFound` when the client cannot be started, `TimedOut`, `Exited` when it ends without success, `Unparsable` when its answer is
    /// not a list of pools. A pool whose own question fails has no space, it is not an error.
    fn pools(&self) -> Result<Vec<StoragePool>, SystemError>;
}

/// The [`StoragePools`] of this machine: the client program.
#[derive(Debug)]
pub(crate) struct StoragePoolTool {
    name: String,
    program: Option<Program>,
    search_path: OsString,
}

impl StoragePoolTool {
    pub(crate) fn new(config: &Config) -> StoragePoolTool {
        let client = config.incus_name().to_string();
        StoragePoolTool {
            program: config.program(&client),
            name: client,
            search_path: config.search_path().to_os_string(),
        }
    }

    /// The answer of `incus query <path>`.
    fn query(&self, path: &str) -> Result<Vec<u8>, SystemError> {
        let failure = |kind| SystemError::new(SystemName::Incus, "query", path, kind);
        let program = self.program.as_ref().ok_or_else(|| {
            SystemError::new(
                SystemName::Incus,
                "query",
                &self.name,
                SystemErrorKind::NotFound,
            )
        })?;
        let args = ["query", path];
        let environment: Vec<(&str, &OsStr)> = Vec::new();
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Incus, "query", path)?;
        if finished.code != Some(0) {
            return Err(failure(SystemErrorKind::Exited(finished.code)));
        }
        Ok(finished.stdout)
    }
}

impl StoragePools for StoragePoolTool {
    fn pools(&self) -> Result<Vec<StoragePool>, SystemError> {
        let list = self.query("/1.0/storage-pools?recursion=1")?;
        let unparsable = || {
            SystemError::new(
                SystemName::Incus,
                "query",
                "/1.0/storage-pools",
                SystemErrorKind::Unparsable,
            )
        };
        let Some(Value::Array(entries)) = serde_json::from_slice::<Value>(&list).ok() else {
            return Err(unparsable());
        };
        let mut pools = Vec::new();
        for entry in &entries {
            let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_string);
            let name = text(entry.get("name")).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let space = self
                .query(&format!("/1.0/storage-pools/{name}/resources"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            let number = |key: &str| {
                space
                    .as_ref()
                    .and_then(|resources| resources.get("space"))
                    .and_then(|space| space.get(key))
                    .and_then(Value::as_i64)
            };
            pools.push(StoragePool {
                driver: text(entry.get("driver")).unwrap_or_default(),
                source: entry
                    .get("config")
                    .and_then(|config| config.get("source"))
                    .and_then(|source| source.as_str().map(str::to_string)),
                total: number("total"),
                used: number("used"),
                name,
            });
        }
        Ok(pools)
    }
}
