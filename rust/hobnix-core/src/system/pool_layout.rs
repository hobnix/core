//! The facts outside `machine.toml` that tell where the pools are, read only (ADR 0036 SA1): the old file with the kind of the bulk pool
//! (`/etc/hs/bulk-type`), and the two settings of the scripts that move the roots of the pool folders (`HS_POOLS_ROOT`, `HS_BULK`).
//! scripts/lib/pools.sh and scripts/lib/bulkpath.sh read them; the table `pools` of `machine.toml` is read through [`super::Machine`].

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::PathBuf;

const DEFAULT_BULK_TYPE_FILE: &str = "/etc/hs/bulk-type";

/// Where the pools are.
pub trait PoolLayout: fmt::Debug + Send + Sync {
    /// Read. The first line of the old file that holds the kind of the bulk pool; None when it cannot be read.
    ///
    /// # Errors
    /// None today.
    fn bulk_type_file_line(&self) -> Result<Option<String>, SystemError>;

    /// Read. `HS_POOLS_ROOT`: the folder the pool folders are under; empty when it is not set (the pool folder is then `/<name>`).
    ///
    /// # Errors
    /// None today.
    fn pools_root(&self) -> Result<String, SystemError>;

    /// Read. `HS_BULK`: the merged view of the `SnapRAID` pool when a test or a unit names one; None when it is not set or empty.
    ///
    /// # Errors
    /// None today.
    fn bulk_view_override(&self) -> Result<Option<String>, SystemError>;

    /// Read. `HS_FAST`: the folder of the legacy pool `fast` when a test or a unit names one; None when it is not set or empty.
    ///
    /// # Errors
    /// None today.
    fn fast_view_override(&self) -> Result<Option<String>, SystemError>;

    /// Read. Whether the path is a folder (`[ -d path ]`).
    ///
    /// # Errors
    /// None today.
    fn is_folder(&self, path: &str) -> Result<bool, SystemError>;
}

/// The [`PoolLayout`] of this machine.
#[derive(Debug)]
pub(crate) struct PoolLayoutFiles {
    bulk_type_file: PathBuf,
    pools_root: String,
    bulk_view: Option<String>,
    fast_view: Option<String>,
}

impl PoolLayoutFiles {
    pub(crate) fn new(config: &Config) -> PoolLayoutFiles {
        PoolLayoutFiles {
            bulk_type_file: PathBuf::from(
                config
                    .filled("HS_BULK_TYPE_FILE")
                    .unwrap_or(DEFAULT_BULK_TYPE_FILE),
            ),
            pools_root: config
                .filled("HS_POOLS_ROOT")
                .unwrap_or_default()
                .to_string(),
            bulk_view: config.filled("HS_BULK").map(str::to_string),
            fast_view: config.filled("HS_FAST").map(str::to_string),
        }
    }
}

impl PoolLayout for PoolLayoutFiles {
    fn bulk_type_file_line(&self) -> Result<Option<String>, SystemError> {
        let Ok(bytes) = fs::read(&self.bulk_type_file) else {
            return Ok(None);
        };
        // `IFS= read -r kind < file`: what is before the first line break
        Ok(Some(
            String::from_utf8_lossy(&bytes)
                .split('\n')
                .next()
                .unwrap_or_default()
                .to_string(),
        ))
    }

    fn pools_root(&self) -> Result<String, SystemError> {
        Ok(self.pools_root.clone())
    }

    fn bulk_view_override(&self) -> Result<Option<String>, SystemError> {
        Ok(self.bulk_view.clone())
    }

    fn fast_view_override(&self) -> Result<Option<String>, SystemError> {
        Ok(self.fast_view.clone())
    }

    fn is_folder(&self, path: &str) -> Result<bool, SystemError> {
        Ok(std::path::Path::new(path).is_dir())
    }
}
