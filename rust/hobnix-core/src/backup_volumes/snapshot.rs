//! Back up one volume: snapshot, mount read only, restic, clean up.

use super::host::{MountSource, ResticCall, VolumeHost};
use super::inventory::Pool;
use super::{Event, Leftover, Problem, ResticTarget, Settings};
use std::path::PathBuf;

/// Name of the Incus snapshot the backup reads.
pub(super) const SNAPSHOT: &str = "hs-backup";

/// The rule of manage-ct.sh for names: letters, digits, `.`, `_`, `-`; not first a dot or a dash; at most 63.
pub(super) fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.len() <= 63
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

/// `<pool>/<volume>` with both parts valid.
pub(super) fn split_id(id: &str) -> Option<(&str, &str)> {
    let (pool, volume) = id.split_once('/')?;
    (valid_name(pool) && valid_name(volume)).then_some((pool, volume))
}

fn mount_source(settings: &Settings, pool: &Pool, volume: &str) -> Result<MountSource, Problem> {
    match pool.driver.as_str() {
        "zfs" => {
            let dataset = pool.dataset.as_deref().ok_or(Problem::PoolUnreadable)?;
            Ok(MountSource::ZfsSnapshot(format!(
                "{dataset}/custom/default_{volume}@snapshot-{SNAPSHOT}"
            )))
        }
        "dir" => Ok(MountSource::BindDir(
            settings
                .pools_dir
                .join(&pool.name)
                .join("custom-snapshots")
                .join(format!("default_{volume}"))
                .join(SNAPSHOT),
        )),
        _ => Err(Problem::DriverNotSupported),
    }
}

fn snapshot_exists(host: &dyn VolumeHost, pool: &str, volume: &str) -> Result<bool, Problem> {
    let path = format!("/1.0/storage-pools/{pool}/volumes/custom/{volume}/snapshots");
    let answer = host
        .incus_query(&path)
        .map_err(|_e| Problem::SnapshotFailed)?;
    let suffix = format!("/{SNAPSHOT}");
    Ok(answer.as_array().is_some_and(|urls| {
        urls.iter()
            .filter_map(|url| url.as_str())
            .any(|url| url.ends_with(&suffix))
    }))
}

fn delete_snapshot(host: &dyn VolumeHost, pool: &str, volume: &str) -> crate::Result<()> {
    host.incus(&[
        "storage", "volume", "snapshot", "delete", pool, volume, SNAPSHOT,
    ])
}

/// Back up one volume. Everything it set up is taken down again; a leftover that stays is reported as an event.
pub(super) fn back_up(
    host: &dyn VolumeHost,
    settings: &Settings,
    target: &ResticTarget,
    pool: Option<&Pool>,
    id: &str,
    emit: &mut dyn FnMut(&Event),
) -> Result<(), Problem> {
    let (pool_name, volume) = split_id(id).ok_or(Problem::NameNotSupported)?;
    let pool = pool.ok_or(Problem::PoolUnreadable)?;
    let source = mount_source(settings, pool, volume)?;
    let dir = settings.mount_base.join(pool_name).join(volume);
    // what an earlier run that died left behind
    if host.is_mounted(&dir) {
        host.unmount(&dir).map_err(|_e| Problem::MountFailed)?;
    }
    if snapshot_exists(host, pool_name, volume)? {
        delete_snapshot(host, pool_name, volume).map_err(|_e| Problem::SnapshotFailed)?;
    }
    host.incus(&[
        "storage", "volume", "snapshot", "create", pool_name, volume, SNAPSHOT,
    ])
    .map_err(|_e| Problem::SnapshotFailed)?;
    let mut leftover = |what: Leftover| emit(&Event::Leftover(id.to_string(), what));
    if host.mount_read_only(&source, &dir).is_err() {
        if delete_snapshot(host, pool_name, volume).is_err() {
            leftover(Leftover::SnapshotDeleteFailed);
        }
        return Err(Problem::MountFailed);
    }
    let call = ResticCall {
        repo: &target.repo,
        password_file: &target.password_file,
        host: &target.host,
        tags: vec!["volume".to_string(), format!("volume:{pool_name}:{volume}")],
        path: PathBuf::from(&dir),
    };
    let backed_up = host
        .restic_backup(&call)
        .map_err(|_e| Problem::ResticFailed);
    if host.unmount(&dir).is_err() {
        leftover(Leftover::UnmountFailed);
    }
    if delete_snapshot(host, pool_name, volume).is_err() {
        leftover(Leftover::SnapshotDeleteFailed);
    }
    backed_up
}
