//! `instance pools`: the Incus storage pools to put a disk on, one line each: name, driver, kind, free bytes, total bytes, source. The lines
//! are those of scripts/ct-pools.sh, byte for byte (tests/ct-pools-rust.sh compares them). The folders that make a pool `bulk` are the
//! defaults of the script; its test knobs `HS_MNT_BULK` and `HS_DISKS_ROOT` are not read here.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::pools::pools;
use crate::system::{Host, StoragePool};

/// The operation `instance pools`.
pub(crate) struct InstancePools;

/// The lines, each ended by a newline.
pub(crate) struct PoolRows(String);

impl SysLines for PoolRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The folders whose pools are the data disks.
const BULK_FOLDERS: [&str; 3] = ["/bulk", "/mnt/bulk", "/var/lib/hs/disks"];

impl Read for InstancePools {
    type Input = NoInput;
    type Output = PoolRows;

    const DECLARATION: Declaration = Declaration {
        name: "instance pools",
        summary: "The storage pools of Incus to put a disk on",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<PoolRows> {
        // an Incus that does not answer is no pool at all (the script ends well and prints nothing)
        let listed = host.storage_pools().pools().unwrap_or_default();
        let apps_pools: Vec<String> = pools(host)
            .unwrap_or_default()
            .into_iter()
            .filter(|pool| pool.role == "apps")
            .map(|pool| pool.name)
            .collect();
        let mut lines = String::new();
        for pool in &listed {
            let free = match (pool.total, pool.used) {
                (Some(total), Some(used)) => total.saturating_sub(used).to_string(),
                _ => "-".to_string(),
            };
            let row = [
                pool.name.clone(),
                pool.driver.clone(),
                kind_of(pool, &apps_pools).to_string(),
                free,
                pool.total
                    .map_or("-".to_string(), |total| total.to_string()),
                pool.source
                    .clone()
                    .filter(|source| !source.is_empty())
                    .unwrap_or_else(|| "-".to_string()),
            ];
            lines.push_str(&row.join("\t"));
            lines.push('\n');
        }
        Ok(PoolRows(lines))
    }
}

/// `fast`: the pool `default` (unless Incus keeps it in a folder of the system disk) and a pool made for an apps pool, whose source starts
/// with that pool's name; `bulk`: a source under a folder of the data disks; any other is `other`.
fn kind_of(pool: &StoragePool, apps_pools: &[String]) -> &'static str {
    let source = pool.source.as_deref().unwrap_or("-");
    let first_word = source.split('/').next().unwrap_or("");
    if (pool.name == "default" && pool.driver != "dir")
        || apps_pools.iter().any(|name| name == first_word)
    {
        return "fast";
    }
    let is_bulk = BULK_FOLDERS.iter().any(|folder| {
        source
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
    });
    if is_bulk { "bulk" } else { "other" }
}
