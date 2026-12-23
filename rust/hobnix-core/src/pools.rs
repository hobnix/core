//! The pools of this server as scripts/lib/pools.sh and scripts/lib/bulkpath.sh know them, read only: the table `pools` of `machine.toml`, or the
//! legacy layout when there is none (`bulk` of the old `bulkType`, and `fast`), and the folder of the merged `SnapRAID` view. Nothing is written
//! and no pool is touched; this only says which pools there are.

use crate::Result;
use crate::system::Host;
use std::collections::BTreeMap;
use toml::{Table, Value};

#[cfg(test)]
mod tests;

/// The kinds of pool.
const KINDS: [&str; 2] = ["zfs", "snapraid"];
/// The roles of a pool.
const ROLES: [&str; 2] = ["data", "apps"];

/// One pool: `name<TAB>role<TAB>kind` of `pools_rows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pool {
    /// The name, which is also its folder and its ZFS pool.
    pub name: String,
    /// `data` or `apps`.
    pub role: String,
    /// `zfs` or `snapraid`.
    pub kind: String,
}

/// The table of `machine.toml`, read as `machine-toml.py` reads it: a file that does not parse or is missing has no value for any key.
fn machine_table(host: &Host) -> Result<Option<Table>> {
    let Some(text) = host.machine().current_text()? else {
        return Ok(None);
    };
    // a file saved on Windows
    Ok(toml::from_str::<Table>(&text.replace("\r\n", "\n")).ok())
}

/// `machine_get bulkType | head -n1`: a text as it is, the first text of a list; anything else cannot be a kind.
fn first_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => match items.first() {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        },
        Value::Integer(_)
        | Value::Float(_)
        | Value::Boolean(_)
        | Value::Datetime(_)
        | Value::Table(_) => String::new(),
    }
}

/// The pools of the table `pools`, sorted by name; None when the key is not set or the file cannot be read (the legacy layout then).
fn configured(table: &Table) -> Option<Vec<Pool>> {
    let value = table.get("pools")?;
    let Value::Table(pools) = value else {
        // a value that is no table: a real answer, with no pool at all
        return Some(Vec::new());
    };
    let sorted: BTreeMap<&String, &Value> = pools.iter().collect();
    Some(
        sorted
            .into_iter()
            .filter_map(|(name, entry)| {
                let Value::Table(entry) = entry else {
                    return None;
                };
                let role = entry.get("role")?.as_str()?;
                let kind = entry.get("kind")?.as_str()?;
                (ROLES.contains(&role) && KINDS.contains(&kind)).then(|| Pool {
                    name: name.replace('\r', ""),
                    role: role.to_string(),
                    kind: kind.to_string(),
                })
            })
            .collect(),
    )
}

/// The legacy layout: `bulk` (data, of the kind `bulkType` says) and `fast` (apps, zfs).
fn legacy(host: &Host, table: Option<&Table>) -> Result<Vec<Pool>> {
    let mut kind = table
        .and_then(|table| table.get("bulkType"))
        .map(first_text)
        .unwrap_or_default();
    if kind.is_empty() {
        kind = host
            .pool_layout()
            .bulk_type_file_line()?
            .unwrap_or_default();
    }
    if !KINDS.contains(&kind.as_str()) {
        kind = "zfs".to_string();
    }
    let pool = |name: &str, role: &str, of_kind: &str| Pool {
        name: name.to_string(),
        role: role.to_string(),
        kind: of_kind.to_string(),
    };
    Ok(vec![
        pool("bulk", "data", &kind),
        pool("fast", "apps", "zfs"),
    ])
}

/// `pools_rows`: the pools by name.
///
/// # Errors
/// What the adapters cannot read.
pub fn pools(host: &Host) -> Result<Vec<Pool>> {
    let table = machine_table(host)?;
    match table.as_ref().and_then(configured) {
        Some(pools) => Ok(pools),
        None => legacy(host, table.as_ref()),
    }
}

/// Whether the bulk pool is a `SnapRAID` pool: some row has the kind `snapraid`.
///
/// # Errors
/// What the adapters cannot read.
pub fn has_snapraid(host: &Host) -> Result<bool> {
    Ok(pools(host)?.iter().any(|pool| pool.kind == "snapraid"))
}

/// `snap_root`: the merged view of the `SnapRAID` pool: `HS_BULK` when set, else the folder of the `SnapRAID` pool, else `/bulk`.
///
/// # Errors
/// What the adapters cannot read.
pub fn snap_root(host: &Host) -> Result<String> {
    let layout = host.pool_layout();
    if let Some(view) = layout.bulk_view_override()? {
        return Ok(view);
    }
    Ok(pools(host)?
        .iter()
        .find(|pool| pool.kind == "snapraid")
        .map_or_else(
            || "/bulk".to_string(),
            |pool| format!("{}/{}", layout.pools_root().unwrap_or_default(), pool.name),
        ))
}

/// `share_root <pool>`: `HS_BULK` or `/bulk` for the legacy `bulk`, `HS_FAST` or `/fast` for the legacy `fast`, else the folder of the pool.
fn share_root(host: &Host, pool: &str) -> Result<String> {
    let layout = host.pool_layout();
    Ok(match pool {
        "bulk" => layout
            .bulk_view_override()?
            .unwrap_or_else(|| "/bulk".to_string()),
        "fast" => layout
            .fast_view_override()?
            .unwrap_or_else(|| "/fast".to_string()),
        other => format!("{}/{other}", layout.pools_root()?),
    })
}

/// `share_tier_role <share>`: the role (`data` or `apps`) of the pool that holds the share in its `shares` or `sensitive` folder; None when no pool does.
/// The data pools are looked at first, then the apps pools, each by name.
///
/// # Errors
/// What the adapters cannot read.
pub fn share_role(host: &Host, share: &str) -> Result<Option<String>> {
    let all = pools(host)?;
    let order: Vec<&Pool> = ["data", "apps"]
        .iter()
        .flat_map(|role| all.iter().filter(move |pool| pool.role == *role))
        .collect();
    let mut folder = None;
    'pools: for pool in &order {
        let root = share_root(host, &pool.name)?;
        for parent in ["shares", "sensitive"] {
            let path = format!("{root}/{parent}/{share}");
            if host.pool_layout().is_folder(&path)? {
                folder = Some(path);
                break 'pools;
            }
        }
    }
    let Some(path) = folder else {
        return Ok(None);
    };
    for pool in &order {
        if path.starts_with(&format!("{}/", share_root(host, &pool.name)?)) {
            return Ok(Some(pool.role.clone()));
        }
    }
    Ok(None)
}
