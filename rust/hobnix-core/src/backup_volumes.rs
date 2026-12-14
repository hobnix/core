//! Volumes attached to instances in the nightly backup (issue #1408).
//!
//! A file custom volume of an instance in the backup is read from an Incus snapshot, mounted read only on the host and saved by
//! restic with its own tags (`volume`, `volume:<pool>:<volume>`, never `ct:<name>`: restoring a container takes the newest `ct:`
//! snapshot). Which volumes are in is decided by `classify` (pure); `scripts/backup-volumes.sh` only renders the lines.

mod classify;
mod files;
mod host;
mod inventory;
mod restore;
mod restore_snapshots;
#[cfg(test)]
mod restore_tests;
mod snapshot;
#[cfg(test)]
mod tests_support;

pub use host::{
    MountSource, RealHost, Repository, ResticCall, RestoreCall, VolumeHost, WritableSource,
};
pub use inventory::Content;
pub use restore::{
    Cleanup, RestoreEvent, RestorePlan, RestoreRepository, RestoreRequest, Step, execute, plan,
};
pub use restore_snapshots::SnapshotInfo;

use crate::{Error, Result};
use std::path::PathBuf;

/// Where the lists and the mounts are.
#[derive(Debug, Clone)]
pub struct Settings {
    /// `HS_STATE_DIR`, default `/var/lib/hs`
    pub state_dir: PathBuf,
    /// `HS_BACKUP_VOLUME_MOUNT`, default `/run/hs/backup-volumes`
    pub mount_base: PathBuf,
    /// `HS_INCUS_POOLS_DIR`, default `/var/lib/incus/storage-pools`
    pub pools_dir: PathBuf,
}

/// The restic repository the volumes go to.
#[derive(Debug, Clone)]
pub struct ResticTarget {
    /// The restic repository directory.
    pub repo: PathBuf,
    /// The file holding the restic repository password.
    pub password_file: PathBuf,
    /// The host name the snapshots are saved under.
    pub host: String,
}

/// Whether a volume is in the backup, left out, not covered or missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Printed as `in`: the volume is backed up.
    In,
    /// Printed as `left-out`: the volume is switched off or kept out on purpose.
    LeftOut,
    /// Printed as `not-covered`: the backup cannot take the volume (block or ISO).
    NotCovered,
    /// Printed as `missing`: the volume is gone.
    Missing,
}

impl State {
    /// The word this state prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            State::In => "in",
            State::LeftOut => "left-out",
            State::NotCovered => "not-covered",
            State::Missing => "missing",
        }
    }
}

/// Why a volume has its backup state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Printed as `attached`: the volume is attached to an instance in the backup.
    Attached,
    /// Printed as `listed`: the volume is on the known list.
    Listed,
    /// Printed as `switched-off`: the volume was left out on purpose.
    SwitchedOff,
    /// Printed as `instance-not-in-backup`: it is attached only to instances outside the backup.
    InstanceNotInBackup,
    /// Printed as `not-attached`: no instance uses the volume.
    NotAttached,
    /// Printed as `block`: a block volume, which the backup does not cover.
    Block,
    /// Printed as `iso`: an ISO volume, which the backup does not cover.
    Iso,
    /// Printed as `gone`: the volume no longer exists.
    Gone,
}

impl Reason {
    /// The word this reason prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            Reason::Attached => "attached",
            Reason::Listed => "listed",
            Reason::SwitchedOff => "switched-off",
            Reason::InstanceNotInBackup => "instance-not-in-backup",
            Reason::NotAttached => "not-attached",
            Reason::Block => "block",
            Reason::Iso => "iso",
            Reason::Gone => "gone",
        }
    }
}

/// Why one volume was not backed up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Printed as `gone`: the volume no longer exists.
    Gone,
    /// Printed as `name-not-supported`: the volume name cannot be used in a path.
    NameNotSupported,
    /// Printed as `driver-not-supported`: the storage driver cannot be read here.
    DriverNotSupported,
    /// Printed as `pool-unreadable`: the storage pool cannot be read.
    PoolUnreadable,
    /// Printed as `snapshot-failed`: the Incus snapshot could not be created.
    SnapshotFailed,
    /// Printed as `mount-failed`: the snapshot could not be mounted read only.
    MountFailed,
    /// Printed as `restic-failed`: restic could not save the volume.
    ResticFailed,
    /// The list of known volumes could not be written (the run is not trusted then).
    ListUnwritable,
}

impl Problem {
    /// The word this problem prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            Problem::Gone => "gone",
            Problem::NameNotSupported => "name-not-supported",
            Problem::DriverNotSupported => "driver-not-supported",
            Problem::PoolUnreadable => "pool-unreadable",
            Problem::SnapshotFailed => "snapshot-failed",
            Problem::MountFailed => "mount-failed",
            Problem::ResticFailed => "restic-failed",
            Problem::ListUnwritable => "list-unwritable",
        }
    }
}

/// What a run could not take down again (a warning: the next run removes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leftover {
    /// Printed as `unmount-failed`: the snapshot mount could not be removed.
    UnmountFailed,
    /// Printed as `snapshot-delete-failed`: the Incus snapshot could not be deleted.
    SnapshotDeleteFailed,
}

impl Leftover {
    /// The word this leftover prints as in the CLI lines.
    pub fn word(&self) -> &'static str {
        match self {
            Leftover::UnmountFailed => "unmount-failed",
            Leftover::SnapshotDeleteFailed => "snapshot-delete-failed",
        }
    }
}

/// One volume with its backup state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The volume id, `<pool>/<volume>`.
    pub id: String,
    /// The backup state of the volume.
    pub state: State,
    /// Why the volume has this state.
    pub reason: Reason,
    /// The instances the volume is attached to.
    pub instances: Vec<String>,
    /// The content type, if known.
    pub content: Option<Content>,
    /// Epoch seconds of the last successful backup, if any.
    pub last_ok: Option<i64>,
    /// The result of the last backup: `Some(true)` ok, `Some(false)` failed.
    pub result: Option<bool>,
}

/// What `run` reports, one per step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A volume backup has started.
    Start(String),
    /// A volume was backed up.
    Ok(String),
    /// A volume could not be backed up, with the reason.
    Failed(String, Problem),
    /// A volume was backed up but something was left behind.
    Leftover(String, Leftover),
    /// A volume was not backed up on purpose, with its state and reason.
    Skipped(String, State, Reason),
    /// No instance in the backup and no known volume: nothing to do.
    None,
}

/// Volumes in this run (`included`), backed up and failed (`included` = `ok` + `failed`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// Volumes taken in this run.
    pub included: usize,
    /// Volumes backed up successfully.
    pub ok: usize,
    /// Volumes that failed.
    pub failed: usize,
}

fn unreadable(error: &Error) -> Error {
    Error::failed(format!("cannot read the Incus storage volumes: {error}"))
}

/// Every custom volume with its state, sorted by id.
///
/// # Errors
/// `Failed` when the Incus volumes or the lists cannot be read.
pub fn list(host: &dyn VolumeHost, settings: &Settings) -> Result<Vec<Entry>> {
    let lists = files::read_lists(settings)?;
    let inventory = inventory::read(host).map_err(|error| unreadable(&error))?;
    Ok(classify::classify(&inventory, &lists))
}

fn nothing_to_do(lists: &files::Lists) -> bool {
    lists.in_backup.is_empty() && lists.known.keys().all(|id| lists.off.contains(id))
}

/// Back up every volume that is in; one that fails does not stop the others.
///
/// # Errors
/// `Failed` when the Incus volumes or the lists cannot be read; a volume that fails is reported as an event and counted in the summary.
pub fn run(
    host: &dyn VolumeHost,
    settings: &Settings,
    restic: &ResticTarget,
    now: i64,
    emit: &mut dyn FnMut(&Event),
) -> Result<Summary> {
    let lists = files::read_lists(settings)?;
    if nothing_to_do(&lists) {
        emit(&Event::None);
        return Ok(Summary::default());
    }
    let inventory = inventory::read(host).map_err(|error| unreadable(&error))?;
    let mut summary = Summary::default();
    let mut results = Vec::new();
    for entry in classify::classify(&inventory, &lists) {
        let id = entry.id.clone();
        let outcome = match (entry.state, entry.reason) {
            (State::In, _) => {
                emit(&Event::Start(id.clone()));
                let pool = id.split_once('/').and_then(|(pool_name, _)| {
                    inventory
                        .pools
                        .iter()
                        .find(|candidate| candidate.name == pool_name)
                });
                let done = snapshot::back_up(host, settings, restic, pool, &id, emit);
                emit(&match done {
                    Ok(()) => Event::Ok(id.clone()),
                    Err(problem) => Event::Failed(id.clone(), problem),
                });
                Some(done.is_ok())
            }
            (State::Missing, _) => {
                emit(&Event::Failed(id.clone(), Problem::Gone));
                Some(false)
            }
            (State::LeftOut, Reason::SwitchedOff) => {
                emit(&Event::Skipped(id, entry.state, entry.reason));
                None
            }
            (State::NotCovered, _)
                if entry.instances.iter().any(|i| lists.in_backup.contains(i)) =>
            {
                emit(&Event::Skipped(id, entry.state, entry.reason));
                None
            }
            _ => None,
        };
        if let Some(ok) = outcome {
            summary.included += 1;
            if ok {
                summary.ok += 1;
            } else {
                summary.failed += 1;
            }
            results.push((entry, ok));
        }
    }
    if rewrite_known(settings, &results, now).is_err() {
        emit(&Event::Failed("-".to_string(), Problem::ListUnwritable));
        summary.failed += 1;
    }
    Ok(summary)
}

/// Re-read both lists first: a `set` made while the run was going wins.
fn rewrite_known(settings: &Settings, results: &[(Entry, bool)], now: i64) -> Result<()> {
    let mut known = files::read_known(settings)?;
    for (entry, ok) in results {
        let old = known
            .get(&entry.id)
            .and_then(|known_entry| known_entry.last_ok);
        known.insert(
            entry.id.clone(),
            files::Known {
                instances: entry.instances.clone(),
                last_ok: if *ok {
                    Some(now)
                } else {
                    old.or(entry.last_ok)
                },
                result: Some(*ok),
            },
        );
    }
    let off = files::read_off(settings)?;
    known.retain(|id, _| !off.contains(id));
    files::write_known(settings, &known)
}

/// Put a volume into the backup (`on`) or leave it out on purpose (`off`). True when something changed.
///
/// # Errors
/// `Refused` for a bad id or a block or ISO volume, `Missing` when the volume does not exist, `Failed` when a list cannot be written.
pub fn set(host: &dyn VolumeHost, settings: &Settings, id: &str, on: bool) -> Result<bool> {
    if snapshot::split_id(id).is_none() {
        return Err(Error::refused(format!(
            "{id}: a volume is written <pool>/<volume> (letters, digits, . _ -)"
        )));
    }
    let mut off = files::read_off(settings)?;
    let mut known = files::read_known(settings)?;
    if !on {
        let changed = off.insert(id.to_string());
        let dropped = known.remove(id).is_some();
        if changed {
            files::write_off(settings, &off)?;
        }
        if dropped {
            files::write_known(settings, &known)?;
        }
        return Ok(changed || dropped);
    }
    let inventory = inventory::read(host).map_err(|error| unreadable(&error))?;
    let volume = inventory
        .volumes
        .iter()
        .find(|candidate| candidate.id() == id)
        .ok_or_else(|| Error::missing(format!("no volume called {id}")))?;
    if volume.content != Content::Filesystem {
        return Err(Error::refused(format!(
            "{id}: a {} volume is not covered by the backup",
            volume.content.word()
        )));
    }
    let was_off = off.remove(id);
    let added = !known.contains_key(id);
    known.entry(id.to_string()).or_default();
    if was_off {
        files::write_off(settings, &off)?;
    }
    if added {
        files::write_known(settings, &known)?;
    }
    Ok(was_off || added)
}

#[cfg(test)]
mod tests {
    use super::tests_support::{Fake, Tmp, target};
    use super::*;
    use serde_json::json;

    fn run_all(fake: &Fake, tmp: &Tmp) -> (Result<Summary>, Vec<Event>) {
        let mut events = Vec::new();
        let result = run(fake, &tmp.settings(), &target(), 1000, &mut |event| {
            events.push(event.clone());
        });
        (result, events)
    }

    fn with_ct1(tmp: &Tmp) {
        tmp.write("backup-instances", "ct1\n");
    }

    fn pos(log: &[String], needle: &str) -> usize {
        log.iter()
            .position(|call| call.contains(needle))
            .unwrap_or_else(|| panic!("no {needle} in {log:?}"))
    }

    #[test]
    fn zfs_call_order() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(
            result.unwrap(),
            Summary {
                included: 1,
                ok: 1,
                failed: 0
            }
        );
        let log = fake.log();
        let calls: Vec<&String> = log
            .iter()
            .filter(|call| !call.starts_with("query"))
            .collect();
        let mnt = tmp.0.join("mnt/fast/data");
        assert_eq!(
            calls,
            [
                "incus storage volume snapshot create fast data hs-backup",
                &format!(
                    "mount zfs fast/incus/custom/default_data@snapshot-hs-backup -> {}",
                    mnt.display()
                ),
                &format!("restic volume,volume:fast:data {}", mnt.display()),
                &format!("umount {}", mnt.display()),
                "incus storage volume snapshot delete fast data hs-backup",
            ]
        );
        assert!(events.contains(&Event::Start("fast/data".into())));
        assert!(events.contains(&Event::Ok("fast/data".into())));
        assert!(events.contains(&Event::Skipped(
            "fast/blk".into(),
            State::NotCovered,
            Reason::Block
        )));
    }

    #[test]
    fn restic_tags_never_start_with_ct() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        run_all(&fake, &tmp).0.unwrap();
        let log = fake.log();
        let call = &log[pos(&log, "restic ")];
        assert!(
            call.starts_with("restic volume,volume:fast:data "),
            "{call}"
        );
        assert!(!call.contains("ct:"));
    }

    #[test]
    fn dir_pool_binds_the_snapshot_folder() {
        let (tmp, fake) = (Tmp::new(), Fake::default());
        fake.pool(
            "d",
            "dir",
            &[],
            &[("v", "filesystem", &["/1.0/instances/ct1"])],
        );
        with_ct1(&tmp);
        run_all(&fake, &tmp).0.unwrap();
        let log = fake.log();
        assert!(
            log[pos(&log, "mount ")]
                .starts_with("mount bind /pools/d/custom-snapshots/default_v/hs-backup -> ")
        );
    }

    #[test]
    fn leftovers_are_removed_first() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        fake.mounted
            .borrow_mut()
            .insert(tmp.0.join("mnt/fast/data"));
        fake.answers.borrow_mut().insert(
            "/1.0/storage-pools/fast/volumes/custom/data/snapshots".into(),
            json!(["/1.0/storage-pools/fast/volumes/custom/data/snapshots/hs-backup"]),
        );
        run_all(&fake, &tmp).0.unwrap();
        let log = fake.log();
        assert!(pos(&log, "umount") < pos(&log, "snapshot delete"));
        assert!(pos(&log, "snapshot delete") < pos(&log, "snapshot create"));
        assert!(pos(&log, "snapshot create") < pos(&log, "mount zfs"));
    }

    #[test]
    fn snapshot_failure_means_no_mount() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        fake.fail_on("snapshot create");
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(result.unwrap().failed, 1);
        assert!(events.contains(&Event::Failed("fast/data".into(), Problem::SnapshotFailed)));
        assert!(!fake.log().iter().any(|call| call.starts_with("mount")));
    }

    #[test]
    fn mount_failure_deletes_the_snapshot() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        fake.fail_on("mount ");
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(result.unwrap().failed, 1);
        assert!(events.contains(&Event::Failed("fast/data".into(), Problem::MountFailed)));
        let log = fake.log();
        assert!(pos(&log, "snapshot delete") > pos(&log, "mount "));
        assert!(!log.iter().any(|call| call.starts_with("restic")));
    }

    #[test]
    fn restic_failure_cleans_up_and_the_next_volume_goes_on() {
        let (tmp, fake) = (Tmp::new(), Fake::default());
        fake.pool(
            "fast",
            "zfs",
            &[("zfs.pool_name", "fast/incus")],
            &[
                ("a", "filesystem", &["/1.0/instances/ct1"]),
                ("b", "filesystem", &["/1.0/instances/ct1"]),
            ],
        );
        with_ct1(&tmp);
        fake.fail_on("restic volume,volume:fast:a ");
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(
            result.unwrap(),
            Summary {
                included: 2,
                ok: 1,
                failed: 1
            }
        );
        assert!(events.contains(&Event::Failed("fast/a".into(), Problem::ResticFailed)));
        assert!(events.contains(&Event::Ok("fast/b".into())));
        assert!(fake.mounted.borrow().is_empty());
        let deletes = fake
            .log()
            .iter()
            .filter(|call| call.contains("snapshot delete"))
            .count();
        assert_eq!(deletes, 2);
        assert!(
            tmp.read("backup-volumes")
                .contains("fast/a\tct1\t-\tfailed")
        );
        assert!(tmp.read("backup-volumes").contains("fast/b\tct1\t1000\tok"));
    }

    #[test]
    fn cleanup_trouble_is_a_warning() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        fake.fail_on("umount");
        fake.fail_on("snapshot delete");
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(result.unwrap().failed, 0);
        assert!(events.contains(&Event::Leftover(
            "fast/data".into(),
            Leftover::UnmountFailed
        )));
        assert!(events.contains(&Event::Leftover(
            "fast/data".into(),
            Leftover::SnapshotDeleteFailed
        )));
    }

    #[test]
    fn known_volume_that_is_gone_fails() {
        let (tmp, fake) = (Tmp::new(), Fake::default());
        fake.pool("fast", "zfs", &[("zfs.pool_name", "fast/incus")], &[]);
        tmp.write("backup-volumes", "fast/old\t-\t5\tok\n");
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(
            result.unwrap(),
            Summary {
                included: 1,
                ok: 0,
                failed: 1
            }
        );
        assert_eq!(events, [Event::Failed("fast/old".into(), Problem::Gone)]);
        assert_eq!(tmp.read("backup-volumes"), "fast/old\t-\t5\tfailed\n");
    }

    #[test]
    fn other_drivers_and_bad_names_are_named() {
        let (tmp, fake) = (Tmp::new(), Fake::default());
        fake.pool(
            "b",
            "btrfs",
            &[],
            &[("v", "filesystem", &["/1.0/instances/ct1"])],
        );
        fake.pool(
            "z",
            "zfs",
            &[],
            &[("bad name", "filesystem", &["/1.0/instances/ct1"])],
        );
        with_ct1(&tmp);
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(result.unwrap().failed, 2);
        assert!(events.contains(&Event::Failed("b/v".into(), Problem::DriverNotSupported)));
        assert!(events.contains(&Event::Failed(
            "z/bad name".into(),
            Problem::NameNotSupported
        )));
        assert!(!fake.log().iter().any(|call| call.starts_with("incus ")));
    }

    #[test]
    fn zfs_without_a_dataset_is_unreadable() {
        let (tmp, fake) = (Tmp::new(), Fake::default());
        fake.pool(
            "z",
            "zfs",
            &[],
            &[("v", "filesystem", &["/1.0/instances/ct1"])],
        );
        with_ct1(&tmp);
        let (_, events) = run_all(&fake, &tmp);
        assert!(events.contains(&Event::Failed("z/v".into(), Problem::PoolUnreadable)));
    }

    #[test]
    fn nothing_in_means_no_incus_call() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        tmp.write("backup-volumes", "fast/data\t-\t-\tok\n");
        tmp.write("backup-volumes-off", "fast/data\n");
        let (result, events) = run_all(&fake, &tmp);
        assert_eq!(result.unwrap(), Summary::default());
        assert_eq!(events, [Event::None]);
        assert!(fake.log().is_empty());
    }

    #[test]
    fn an_incus_error_fails_the_run() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        fake.fail_on("query /1.0/storage-pools");
        assert!(matches!(run_all(&fake, &tmp).0, Err(Error::Failed(_))));
    }

    #[test]
    fn a_switch_off_during_the_run_wins() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        let dir = tmp.0.join("state");
        *fake.on_restic.borrow_mut() = Some(Box::new(move || {
            std::fs::write(dir.join("backup-volumes-off"), "fast/data\n").unwrap();
        }));
        run_all(&fake, &tmp).0.unwrap();
        assert_eq!(tmp.read("backup-volumes"), "");
    }

    #[test]
    fn set_off_on_and_unchanged() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        let settings = tmp.settings();
        assert!(set(&fake, &settings, "fast/data", true).unwrap());
        assert_eq!(tmp.read("backup-volumes"), "fast/data\t-\t-\t-\n");
        assert!(!set(&fake, &settings, "fast/data", true).unwrap());
        assert!(set(&fake, &settings, "fast/data", false).unwrap());
        assert_eq!(tmp.read("backup-volumes-off"), "fast/data\n");
        assert_eq!(tmp.read("backup-volumes"), "");
        assert!(!set(&fake, &settings, "fast/data", false).unwrap());
        assert!(set(&fake, &settings, "fast/data", true).unwrap());
        assert_eq!(tmp.read("backup-volumes-off"), "");
    }

    #[test]
    fn set_refuses_bad_ids_and_odd_volumes() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        let settings = tmp.settings();
        let long = format!("p/{}", "a".repeat(300));
        for bad in ["", "a", "a/b/c", "../x", "-x/y", "a/b c", long.as_str()] {
            for on in [true, false] {
                assert!(
                    matches!(set(&fake, &settings, bad, on), Err(Error::Refused(_))),
                    "{bad}"
                );
            }
        }
        assert!(matches!(
            set(&fake, &settings, "fast/nope", true),
            Err(Error::Missing(_))
        ));
        assert!(matches!(
            set(&fake, &settings, "fast/blk", true),
            Err(Error::Refused(_))
        ));
        assert!(set(&fake, &settings, "fast/gone", false).unwrap());
    }

    #[test]
    fn list_is_sorted_and_classified() {
        let (tmp, fake) = (Tmp::new(), Fake::standard());
        with_ct1(&tmp);
        let entries = list(&fake, &tmp.settings()).unwrap();
        let words: Vec<_> = entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry.state.word(), entry.reason.word()))
            .collect();
        assert_eq!(
            words,
            [
                ("fast/blk", "not-covered", "block"),
                ("fast/data", "in", "attached")
            ]
        );
    }
}
