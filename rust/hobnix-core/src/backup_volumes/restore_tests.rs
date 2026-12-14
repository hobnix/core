//! The restore of a volume into a new volume, on the fake machine.

use super::host::Repository;
use super::restore::{
    Cleanup, RestoreEvent, RestorePlan, RestoreRepository, RestoreRequest, Step, execute, plan,
};
use super::tests_support::{Fake, SNAPSHOTS, Tmp};
use crate::Error;
use std::path::PathBuf;

/// 2026-12-14 12:00 UTC
const NOW: i64 = 1_797_249_600;

fn repository() -> RestoreRepository {
    RestoreRepository {
        repository: Repository::Directory(PathBuf::from("/repo")),
        password_file: PathBuf::from("/pw"),
    }
}

fn fake_with_snapshots() -> Fake {
    let fake = Fake::standard();
    *fake.snapshots_json.borrow_mut() = SNAPSHOTS.to_string();
    fake
}

fn request<'a>(snapshot: Option<&'a str>, name: Option<&'a str>) -> RestoreRequest<'a> {
    RestoreRequest {
        id: "fast/data",
        snapshot,
        name,
    }
}

fn the_plan(fake: &Fake, tmp: &Tmp, wanted: &RestoreRequest<'_>) -> crate::Result<RestorePlan> {
    plan(fake, &tmp.settings(), &repository(), wanted, NOW)
}

fn without_queries(fake: &Fake) -> Vec<String> {
    fake.log()
        .into_iter()
        .filter(|call| !call.starts_with("query"))
        .collect()
}

#[test]
fn the_newest_snapshot_of_the_volume_is_taken_never_a_ct_one() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    let made = the_plan(&fake, &tmp, &request(None, None)).unwrap();
    assert_eq!(made.snapshot.id, "cccc3333dddd4444");
    assert_eq!(made.new_name, "data-restored-20261214");
    assert_eq!((made.pool.as_str(), made.volume.as_str()), ("fast", "data"));
    assert!(
        fake.log()
            .iter()
            .any(|call| call.ends_with("volume:fast:data") && call.starts_with("restic-snapshots"))
    );
    let named = the_plan(&fake, &tmp, &request(Some("aaaa"), Some("old"))).unwrap();
    assert_eq!(named.snapshot.id, "aaaa1111bbbb2222");
    assert_eq!(named.new_name, "old");
    let ct_snapshot = the_plan(&fake, &tmp, &request(Some("eeee5555"), None));
    assert!(matches!(ct_snapshot, Err(Error::Missing(_))));
}

#[test]
fn a_bad_snapshot_word_and_an_unknown_pool_or_backup_are_refused() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    let bad = the_plan(&fake, &tmp, &request(Some("../x"), None));
    assert!(matches!(bad, Err(Error::Refused(_))));
    let wanted = RestoreRequest {
        id: "nopool/data",
        snapshot: None,
        name: None,
    };
    assert!(matches!(
        the_plan(&fake, &tmp, &wanted),
        Err(Error::Missing(_))
    ));
    *fake.snapshots_json.borrow_mut() = "[]".to_string();
    assert!(matches!(
        the_plan(&fake, &tmp, &request(None, None)),
        Err(Error::Missing(_))
    ));
    let block = RestoreRequest {
        id: "fast/blk",
        snapshot: None,
        name: None,
    };
    assert!(matches!(
        the_plan(&fake, &tmp, &block),
        Err(Error::Refused(_))
    ));
}

#[test]
fn a_taken_default_name_gets_a_counter() {
    let (tmp, fake) = (Tmp::new(), Fake::default());
    *fake.snapshots_json.borrow_mut() = SNAPSHOTS.to_string();
    fake.pool(
        "fast",
        "zfs",
        &[("zfs.pool_name", "fast/incus")],
        &[
            ("data", "filesystem", &[]),
            ("data-restored-20261214", "filesystem", &[]),
            ("data-restored-20261214-2", "filesystem", &[]),
        ],
    );
    let made = the_plan(&fake, &tmp, &request(None, None)).unwrap();
    assert_eq!(made.new_name, "data-restored-20261214-3");
}

#[test]
fn an_existing_target_is_refused_with_its_own_message() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    let refused = the_plan(&fake, &tmp, &request(None, Some("data"))).unwrap_err();
    assert!(
        matches!(&refused, Error::Refused(reason) if reason.message().contains("exists already"))
    );
    let bad_name = the_plan(&fake, &tmp, &request(None, Some("-x")));
    assert!(matches!(bad_name, Err(Error::Refused(_))));
    assert!(
        without_queries(&fake)
            .iter()
            .all(|call| call.starts_with("restic-snapshots"))
    );
}

fn run(fake: &Fake, tmp: &Tmp) -> (crate::Result<()>, Vec<RestoreEvent>) {
    let made = the_plan(fake, tmp, &request(None, None)).unwrap();
    let mut events = Vec::new();
    let done = execute(fake, &tmp.settings(), &repository(), &made, &mut |event| {
        events.push(*event);
    });
    (done, events)
}

#[test]
fn a_restore_creates_mounts_restores_and_unmounts_in_order() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    let (done, events) = run(&fake, &tmp);
    done.unwrap();
    assert!(events.is_empty());
    let mnt = tmp.0.join("mnt/fast/data-restored-20261214");
    let calls = without_queries(&fake);
    assert_eq!(
        &calls[1..],
        [
            "incus storage volume create fast data-restored-20261214".to_string(),
            format!(
                "mount-rw zfs fast/incus/custom/default_data-restored-20261214 -> {}",
                mnt.display()
            ),
            format!(
                "restic-restore Directory(\"/repo\") /pw cccc3333dddd4444:/run/hs/backup-volumes/fast/data -> {}",
                mnt.display()
            ),
            format!("umount {}", mnt.display()),
        ]
    );
    assert!(fake.mounted.borrow().is_empty());
}

#[test]
fn the_offsite_repository_goes_to_restic_as_an_address_file() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    let offsite = RestoreRepository {
        repository: Repository::AddressFile(PathBuf::from("/state/off.repo")),
        password_file: PathBuf::from("/state/off.pw"),
    };
    let made = plan(&fake, &tmp.settings(), &offsite, &request(None, None), NOW).unwrap();
    execute(&fake, &tmp.settings(), &offsite, &made, &mut |_| {}).unwrap();
    assert!(fake.log().iter().any(|call| {
        call.contains("AddressFile(\"/state/off.repo\") /state/off.pw cccc3333dddd4444:")
    }));
}

#[test]
fn a_failure_after_the_create_unmounts_and_deletes_the_new_volume() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    fake.fail_on("restic-restore");
    let (done, events) = run(&fake, &tmp);
    assert!(matches!(done, Err(Error::Failed(_))));
    assert_eq!(
        events,
        [RestoreEvent::Failed(Step::Restore, Cleanup::Removed)]
    );
    let calls = without_queries(&fake);
    let tail: Vec<&String> = calls.iter().rev().take(2).collect();
    assert!(tail[0].starts_with("incus storage volume delete fast data-restored-20261214"));
    assert!(tail[1].starts_with("umount "));
    assert!(fake.mounted.borrow().is_empty());
}

#[test]
fn a_failed_mount_deletes_the_new_volume() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    fake.fail_on("mount-rw");
    let (done, events) = run(&fake, &tmp);
    assert!(done.is_err());
    assert_eq!(
        events,
        [RestoreEvent::Failed(Step::Mount, Cleanup::Removed)]
    );
}

#[test]
fn a_failed_create_deletes_nothing() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    fake.fail_on("volume create");
    let (done, events) = run(&fake, &tmp);
    assert!(done.is_err());
    assert_eq!(
        events,
        [RestoreEvent::Failed(Step::Create, Cleanup::NoVolume)]
    );
    assert!(!fake.log().iter().any(|call| call.contains("delete")));
}

#[test]
fn a_volume_that_holds_all_files_but_stays_mounted_is_not_deleted() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    fake.fail_on("umount");
    let (done, events) = run(&fake, &tmp);
    assert!(done.is_err());
    assert_eq!(events, [RestoreEvent::Failed(Step::Unmount, Cleanup::Kept)]);
    assert!(!fake.log().iter().any(|call| call.contains("delete")));
}

#[test]
fn a_restore_that_cannot_unmount_either_keeps_the_volume() {
    let (tmp, fake) = (Tmp::new(), fake_with_snapshots());
    fake.fail_on("restic-restore");
    fake.fail_on("umount");
    let (_, events) = run(&fake, &tmp);
    assert_eq!(events, [RestoreEvent::Failed(Step::Restore, Cleanup::Kept)]);
}

#[test]
fn a_dir_pool_restores_into_the_folder_of_the_new_volume_without_a_mount() {
    let (tmp, fake) = (Tmp::new(), Fake::default());
    *fake.snapshots_json.borrow_mut() = SNAPSHOTS.replace("fast", "slow");
    fake.pool("slow", "dir", &[], &[("data", "filesystem", &[])]);
    let wanted = RestoreRequest {
        id: "slow/data",
        snapshot: None,
        name: Some("copy"),
    };
    let made = plan(&fake, &tmp.settings(), &repository(), &wanted, NOW).unwrap();
    execute(&fake, &tmp.settings(), &repository(), &made, &mut |_| {}).unwrap();
    let calls = without_queries(&fake);
    assert!(!calls.iter().any(|call| call.contains("mount")));
    assert!(
        calls
            .last()
            .unwrap()
            .ends_with("-> /pools/slow/custom/default_copy")
    );
}
