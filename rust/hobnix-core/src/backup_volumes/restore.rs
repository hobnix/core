//! Restore a volume of the backup into a NEW volume of the same pool (issue #1408). The new volume is made, mounted on the host,
//! filled by `restic restore` and unmounted again. Nothing is written into an existing volume, and the instance the original is
//! attached to is not touched.

use super::Settings;
use super::host::{Repository, RestoreCall, VolumeHost, WritableSource};
use super::inventory::{self, Content, Inventory, Pool};
use super::restore_snapshots::{self, SnapshotInfo};
use super::snapshot::{split_id, valid_name};
use crate::{Error, Result};
use std::path::PathBuf;

/// The most `-2`, `-3` ... a default name goes up to before the restore asks for `--as`.
const MOST_NAMES: u32 = 99;

/// The restic repository a restore reads from.
#[derive(Debug, Clone)]
pub struct RestoreRepository {
    /// Where the repository is.
    pub repository: Repository,
    /// The file holding the restic repository password.
    pub password_file: PathBuf,
}

/// What to restore.
#[derive(Debug, Clone, Copy)]
pub struct RestoreRequest<'a> {
    /// The volume as `<pool>/<volume>`.
    pub id: &'a str,
    /// A snapshot id (at least four hex characters); `None` is the newest snapshot of the volume.
    pub snapshot: Option<&'a str>,
    /// The name of the new volume; `None` makes `<volume>-restored-<YYYYMMDD>`.
    pub name: Option<&'a str>,
}

/// What a restore is going to do, shown before anything is changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePlan {
    /// The storage pool of the original and of the new volume.
    pub pool: String,
    /// The original volume.
    pub volume: String,
    /// The snapshot that is read.
    pub snapshot: SnapshotInfo,
    /// The new volume.
    pub new_name: String,
}

/// The step of a restore that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Printed as `create`: the new volume could not be made.
    Create,
    /// Printed as `mount`: the new volume could not be mounted on the host.
    Mount,
    /// Printed as `restore`: restic could not restore the files.
    Restore,
    /// Printed as `unmount`: the new volume could not be unmounted again (it holds the files).
    Unmount,
}

impl Step {
    /// The word this step prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            Step::Create => "create",
            Step::Mount => "mount",
            Step::Restore => "restore",
            Step::Unmount => "unmount",
        }
    }
}

/// What happened to the new volume after a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleanup {
    /// Printed as `none`: no volume was made.
    NoVolume,
    /// Printed as `removed`: the new volume was made by this run, held nothing or only part of the files, and is deleted.
    Removed,
    /// Printed as `kept`: the new volume stays (it is still mounted, holds all files, or could not be deleted).
    Kept,
}

impl Cleanup {
    /// The word this outcome prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            Cleanup::NoVolume => "none",
            Cleanup::Removed => "removed",
            Cleanup::Kept => "kept",
        }
    }
}

/// What a restore tells while it works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreEvent {
    /// A step failed and the new volume was dealt with as said.
    Failed(Step, Cleanup),
}

/// Where the files of the new volume are written: a mount of the dataset (zfs) or the folder of the volume (dir).
struct Place {
    mount: Option<WritableSource>,
    dir: PathBuf,
}

/// A step that failed, and whether the new volume is still mounted.
struct Failure {
    step: Step,
    cause: Error,
    mounted: bool,
}

fn place(settings: &Settings, pool: &Pool, new_name: &str) -> Result<Place> {
    match pool.driver.as_str() {
        "zfs" => {
            let dataset = pool.dataset.as_deref().ok_or_else(|| {
                Error::failed(format!(
                    "{}: the storage pool has no dataset name",
                    pool.name
                ))
            })?;
            Ok(Place {
                mount: Some(WritableSource::ZfsDataset(format!(
                    "{dataset}/custom/default_{new_name}"
                ))),
                dir: settings.mount_base.join(&pool.name).join(new_name),
            })
        }
        "dir" => Ok(Place {
            mount: None,
            dir: settings
                .pools_dir
                .join(&pool.name)
                .join("custom")
                .join(format!("default_{new_name}")),
        }),
        other => Err(Error::refused(format!(
            "{}: a storage pool of type {other} is not supported yet (only zfs and dir)",
            pool.name
        ))),
    }
}

fn new_volume_name(
    inventory: &Inventory,
    pool: &str,
    volume: &str,
    asked: Option<&str>,
    now: i64,
) -> Result<String> {
    let taken = |name: &str| {
        inventory
            .volumes
            .iter()
            .any(|existing| existing.pool == pool && existing.name == name)
    };
    if let Some(name) = asked {
        if !valid_name(name) {
            return Err(Error::refused(format!(
                "{name}: a volume name has letters, digits, . _ - (at most 63)"
            )));
        }
        if taken(name) {
            return Err(Error::refused(format!(
                "{pool}/{name} exists already: a restore never writes into an existing volume, give another name with --as"
            )));
        }
        return Ok(name.to_string());
    }
    let base = format!("{volume}-restored-{}", restore_snapshots::date_stamp(now));
    let candidates = std::iter::once(base.clone())
        .chain((2..=MOST_NAMES).map(|count| format!("{base}-{count}")));
    for candidate in candidates {
        if !valid_name(&candidate) {
            break;
        }
        if !taken(&candidate) {
            return Ok(candidate);
        }
    }
    Err(Error::refused(format!(
        "no free name for the new volume next to {pool}/{volume}: give one with --as"
    )))
}

fn snapshot_word(text: Option<&str>) -> Result<Option<&str>> {
    match text {
        None | Some("latest") => Ok(None),
        Some(id)
            if (4..=64).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            Ok(Some(id))
        }
        Some(other) => Err(Error::refused(format!(
            "{other}: a snapshot is latest or an id from hs backup list"
        ))),
    }
}

/// What a restore would do, and nothing changed: the snapshot, the new name and the pool are chosen here.
///
/// # Errors
/// `Refused` for a bad id, name or snapshot, a name that is taken, a block or ISO volume or a pool type that is not supported;
/// `Missing` when the pool or a backup of the volume does not exist; `Failed` when Incus or restic cannot be read.
pub fn plan(
    host: &dyn VolumeHost,
    settings: &Settings,
    restic: &RestoreRepository,
    request: &RestoreRequest<'_>,
    now: i64,
) -> Result<RestorePlan> {
    let (pool_name, volume) = split_id(request.id).ok_or_else(|| {
        Error::refused(format!(
            "{}: a volume is written <pool>/<volume> (letters, digits, . _ -)",
            request.id
        ))
    })?;
    let wanted = snapshot_word(request.snapshot)?;
    let inventory = inventory::read(host).map_err(|error| {
        Error::failed(format!("cannot read the Incus storage volumes: {error}"))
    })?;
    let pool = inventory
        .pools
        .iter()
        .find(|candidate| candidate.name == pool_name)
        .ok_or_else(|| Error::missing(format!("no storage pool called {pool_name}")))?;
    let original = inventory
        .volumes
        .iter()
        .find(|candidate| candidate.pool == pool_name && candidate.name == volume);
    if original.is_some_and(|found| found.content != Content::Filesystem) {
        return Err(Error::refused(format!(
            "{}: a block or ISO volume is not covered by the backup, so there is nothing to restore",
            request.id
        )));
    }
    let tag = restore_snapshots::volume_tag(pool_name, volume);
    let answer = host.restic_snapshots(&restic.repository, &restic.password_file, &tag)?;
    let snapshot = restore_snapshots::pick(restore_snapshots::parse(&answer, &tag)?, wanted)
        .ok_or_else(|| Error::missing(format!("no backup of the volume {}", request.id)))?;
    let new_name = new_volume_name(&inventory, pool_name, volume, request.name, now)?;
    place(settings, pool, &new_name)?;
    Ok(RestorePlan {
        pool: pool_name.to_string(),
        volume: volume.to_string(),
        snapshot,
        new_name,
    })
}

fn fill(
    host: &dyn VolumeHost,
    restic: &RestoreRepository,
    plan: &RestorePlan,
    place: &Place,
) -> std::result::Result<(), Failure> {
    let step_failed = |step, cause, mounted| Failure {
        step,
        cause,
        mounted,
    };
    if let Some(source) = &place.mount {
        host.mount_writable(source, &place.dir)
            .map_err(|cause| step_failed(Step::Mount, cause, false))?;
    }
    let call = RestoreCall {
        repository: &restic.repository,
        password_file: &restic.password_file,
        source: format!("{}:{}", plan.snapshot.id, plan.snapshot.folder),
        target: &place.dir,
    };
    let restored = host.restic_restore(&call);
    let mounted = place.mount.is_some();
    let unmounted = if mounted {
        host.unmount(&place.dir)
    } else {
        Ok(())
    };
    match (restored, unmounted) {
        (Err(cause), Err(_)) => Err(step_failed(Step::Restore, cause, true)),
        (Err(cause), Ok(())) => Err(step_failed(Step::Restore, cause, false)),
        (Ok(()), Err(cause)) => Err(step_failed(Step::Unmount, cause, true)),
        (Ok(()), Ok(())) => Ok(()),
    }
}

fn delete_new_volume(host: &dyn VolumeHost, plan: &RestorePlan) -> Cleanup {
    let deleted = host.incus(&["storage", "volume", "delete", &plan.pool, &plan.new_name]);
    if deleted.is_ok() {
        Cleanup::Removed
    } else {
        Cleanup::Kept
    }
}

/// Make the new volume of `plan` and fill it. After a failure past the create, the volume this run made is unmounted and deleted
/// (it is empty or partial); one that is still mounted, or that holds all the files, is kept.
///
/// # Errors
/// `Failed` naming the step, with its cause; the outcome for the new volume is told to `emit` first.
pub fn execute(
    host: &dyn VolumeHost,
    settings: &Settings,
    restic: &RestoreRepository,
    plan: &RestorePlan,
    emit: &mut dyn FnMut(&RestoreEvent),
) -> Result<()> {
    let inventory = inventory::read(host).map_err(|error| {
        Error::failed(format!("cannot read the Incus storage volumes: {error}"))
    })?;
    let pool = inventory
        .pools
        .iter()
        .find(|candidate| candidate.name == plan.pool)
        .ok_or_else(|| Error::missing(format!("no storage pool called {}", plan.pool)))?;
    let place = place(settings, pool, &plan.new_name)?;
    let fail = |step: Step, cleanup, cause: Error, report: &mut dyn FnMut(&RestoreEvent)| {
        report(&RestoreEvent::Failed(step, cleanup));
        Error::failed(format!(
            "restoring {}/{} into {}: the step {} failed",
            plan.pool,
            plan.volume,
            plan.new_name,
            step.word()
        ))
        .because(cause)
    };
    if let Err(cause) = host.incus(&["storage", "volume", "create", &plan.pool, &plan.new_name]) {
        return Err(fail(Step::Create, Cleanup::NoVolume, cause, emit));
    }
    match fill(host, restic, plan, &place) {
        Ok(()) => Ok(()),
        Err(failure) => {
            let keep = failure.mounted || failure.step == Step::Unmount;
            let cleanup = if keep {
                Cleanup::Kept
            } else {
                delete_new_volume(host, plan)
            };
            Err(fail(failure.step, cleanup, failure.cause, emit))
        }
    }
}
