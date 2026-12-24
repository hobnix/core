//! The storage pools Incus knows (ADR 0036 SA9; scripts/ct-pools.sh): their name, driver and source folder, and the space each says it
//! has. Read only: two kinds of question to the client's API, `/1.0/storage-pools?recursion=1` and `/1.0/storage-pools/<name>/resources`.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::incus_query::IncusQuery;
use serde_json::Value;
use std::fmt;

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
    client: IncusQuery,
}

impl StoragePoolTool {
    pub(crate) fn new(config: &Config) -> StoragePoolTool {
        StoragePoolTool {
            client: IncusQuery::new(config),
        }
    }
}

impl StoragePools for StoragePoolTool {
    fn pools(&self) -> Result<Vec<StoragePool>, SystemError> {
        let list = self.client.run("/1.0/storage-pools?recursion=1")?;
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
                .client
                .run(&format!("/1.0/storage-pools/{name}/resources"))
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
