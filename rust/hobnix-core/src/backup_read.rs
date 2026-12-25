//! The read modes `--shares`, `--overview` and `--state` of scripts/backup.sh (#1443); the lines are the contract of `hs sys backup shares|overview`.
//!
//! The share folders of the pools, the lists in the state folder (`backup-off`, `backup-on`, `backup-instances`, `share-sizes`) and the
//! sizes of ZFS are joined here. Everything is read only: writing `backup-on` the first time (`migrate_on`) stays in backup.sh, which
//! does it before it calls this code. The resolved inputs (the tier roots, the setting of new shares, the DC name) come as arguments.
//! The Bash functions of backup.sh stay as the way back while the 0.15 beta runs, so the details of them are kept, quirks included.

mod listing;
mod repository;
mod rules;
mod sizes;
mod snapshots;
mod state;
#[cfg(test)]
mod tests;

use crate::Result;
use crate::error::Error;
use crate::system::Host;
use std::path::PathBuf;

/// Where the volume layout of the bulk pool is written; `zfs` when the file is not there.
pub const BULK_TYPE_FILE: &str = "/etc/hs/bulk-type";

/// What a share folder that is not in a list does: `backupNewShares`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewShares {
    /// A new share is in the backup (the old rule: only `backup-off` switches shares off).
    On,
    /// A new share is off until it is in `backup-on`.
    Off,
}

impl NewShares {
    /// `on` or `off`.
    ///
    /// # Errors
    /// Refused for any other word.
    pub fn parse(word: &str) -> Result<NewShares> {
        match word {
            "on" => Ok(NewShares::On),
            "off" => Ok(NewShares::Off),
            other => Err(Error::refused(format!(
                "new shares are on or off, not {other}"
            ))),
        }
    }
}

/// The two folders of a pool that hold share folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareKind {
    /// The folder `shares`.
    Shares,
    /// The folder `sensitive`.
    Sensitive,
}

impl ShareKind {
    /// The name of the folder, as the lines print it.
    pub fn word(self) -> &'static str {
        match self {
            ShareKind::Shares => "shares",
            ShareKind::Sensitive => "sensitive",
        }
    }
}

/// What the read modes need to know, all of it resolved by the caller.
#[derive(Debug, Clone)]
pub struct ReadSettings {
    /// The state folder: `backup-off`, `backup-on`, `backup-instances` and `share-sizes` are in it.
    pub state_dir: PathBuf,
    /// The tier roots in the order of `share_tiers` and `share_root` of backup.sh; may be empty.
    pub roots: Vec<PathBuf>,
    /// The setting `backupNewShares`.
    pub new_shares: NewShares,
    /// `$BULK` of backup.sh.
    pub bulk: PathBuf,
    /// `$FAST` of backup.sh.
    pub fast: PathBuf,
    /// The file that says how the bulk pool is laid out, [`BULK_TYPE_FILE`] on a server.
    pub bulk_type_file: PathBuf,
}

/// A folder of a share on one of the pools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareFolder {
    /// The folder it is in.
    pub kind: ShareKind,
    /// The name of the share.
    pub name: String,
    /// `<root>/<kind>/<name>`.
    pub path: PathBuf,
}

/// Whether a share is in the backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// In the backup.
    On,
    /// Left out.
    Off,
}

impl Switch {
    /// `on` or `off`.
    pub fn word(self) -> &'static str {
        match self {
            Switch::On => "on",
            Switch::Off => "off",
        }
    }
}

/// One line of `--overview`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewRow {
    /// `shares`, `sensitive`, `ct` or `always`.
    pub kind: String,
    /// The name of the share, the instance or the part.
    pub name: String,
    /// Whether it is in the backup.
    pub switch: Switch,
    /// What it uses; None when that is not known.
    pub bytes: Option<u64>,
}

pub use listing::{instances, is_off, share_folders};
pub use repository::repository_lines;
pub use rules::{RulesSettings, rules_lines};
pub use snapshots::{find_lines, snapshot_lines};
pub(crate) use snapshots::{head, time_cell, tsv_text};
pub use state::{OFFSITE_FILE, PassState, RESULT_FILE, StateSettings, TIMER, state_lines};

/// The lines of `--shares`, without the line end.
///
/// # Errors
/// Failed when a list in the state folder is over its size limit.
pub fn share_lines(settings: &ReadSettings, dc: &str) -> Result<Vec<String>> {
    let rule = listing::OffRule::load(settings)?;
    let mut lines = Vec::new();
    for folder in share_folders(settings) {
        let word = rule.switch(&folder.name).word();
        lines.push(format!("share\t{}\t{word}", folder.name));
    }
    for name in instances(settings)? {
        lines.push(format!("ct\t{name}\ton"));
    }
    lines.push(format!("always\tdomain controller {dc}\ton"));
    lines.push("always\thost files\ton".to_string());
    Ok(lines)
}

/// The rows of `--overview`: the shares with their sizes, the instances, then the parts that are always in.
///
/// # Errors
/// Failed when a list in the state folder is over its size limit.
pub fn overview_rows(host: &Host, settings: &ReadSettings) -> Result<Vec<OverviewRow>> {
    let rule = listing::OffRule::load(settings)?;
    let mut rows = Vec::new();
    for folder in share_folders(settings) {
        rows.push(OverviewRow {
            kind: folder.kind.word().to_string(),
            switch: rule.switch(&folder.name),
            bytes: sizes::share_bytes(host, settings, &folder.path)?,
            name: folder.name,
        });
    }
    let row = |kind: &str, name: String| OverviewRow {
        kind: kind.to_string(),
        name,
        switch: Switch::On,
        bytes: None,
    };
    for name in instances(settings)? {
        rows.push(row("ct", name));
    }
    rows.push(row("always", "domain controller".to_string()));
    rows.push(row("always", "host files".to_string()));
    Ok(rows)
}

/// The line of a row: kind, name, `on` or `off`, and the bytes or `-`, with tabs between.
pub fn overview_line(row: &OverviewRow) -> String {
    let bytes = row
        .bytes
        .map_or_else(|| "-".to_string(), |count| count.to_string());
    format!("{}\t{}\t{}\t{bytes}", row.kind, row.name, row.switch.word())
}
