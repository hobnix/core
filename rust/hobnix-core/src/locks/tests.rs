use super::*;
use crate::db::tests::TempDir;
use crate::system::FlockMode;
use crate::system::fake::{FakeKernel, FakeLockKernel};
use crate::{Error, Result};
use std::error::Error as _;
use std::fs;
use std::thread;
use std::time::Instant;

fn name(text: &str) -> InstanceName {
    InstanceName::try_from(text.to_string()).expect("a name")
}

pub(super) fn instance(text: &str) -> LockKey {
    LockKey::Instance(name(text))
}

pub(super) fn paths(folder: &TempDir) -> LockPaths {
    LockPaths {
        storage: folder.0.join("bulk.lock"),
        storage_admin: folder.0.join("bulk.admin"),
        dir: folder.0.join("run/lock"),
    }
}

fn job() -> Label {
    Label {
        unit: Some("hs-job-x".to_string()),
        job: Some("20261203-120000-instance-start-abcd".to_string()),
        what: "instance start".to_string(),
    }
}

pub(super) fn take_now(paths: &LockPaths, keys: impl IntoIterator<Item = LockKey>) -> Result<Held> {
    take(
        paths,
        &LockSet::new(keys),
        &job(),
        Wait::No,
        &FakeKernel::default(),
    )
}

pub(super) fn busy_of(error: &Error) -> &Busy {
    error
        .source()
        .and_then(|source| source.downcast_ref::<Busy>())
        .expect("a busy lock")
}

#[test]
fn the_order_is_storage_all_then_names_sorted() {
    let set = LockSet::new([
        instance("b"),
        LockKey::Storage,
        instance("a"),
        instance("a"),
    ]);
    assert_eq!(
        set.keys(),
        [
            LockKey::Storage,
            LockKey::AllInstances(Mode::Shared),
            instance("a"),
            instance("b")
        ]
    );
    let all = LockSet::new([instance("b"), LockKey::AllInstances(Mode::Exclusive)]);
    assert_eq!(all.keys(), [LockKey::AllInstances(Mode::Exclusive)]);
    assert_eq!(
        LockSet::new([name("B"), name("a"), name("A-1")].map(LockKey::Instance)).keys(),
        [
            LockKey::AllInstances(Mode::Shared),
            instance("A-1"),
            instance("B"),
            instance("a")
        ]
    );
}

#[test]
fn two_instances_do_not_block_each_other() {
    let folder = TempDir::new("locks-two");
    let paths = paths(&folder);
    let _a = take_now(&paths, [instance("a")]).expect("a");
    assert!(take_now(&paths, [instance("b")]).is_ok());
}

#[test]
fn one_instance_blocks_itself() {
    let folder = TempDir::new("locks-itself");
    let paths = paths(&folder);
    let _web = take_now(&paths, [instance("web")]).expect("web");
    let error = take_now(&paths, [instance("web")]).expect_err("taken");
    assert!(matches!(error, Error::Refused(_)), "{error:?}");
    assert_eq!(busy_of(&error).key, instance("web"));
}

#[test]
fn all_exclusive_blocks_one_instance_and_one_blocks_all() {
    let folder = TempDir::new("locks-all");
    let paths = paths(&folder);
    let all = take_now(&paths, [LockKey::AllInstances(Mode::Exclusive)]).expect("all");
    let one = take_now(&paths, [instance("web")]).expect_err("all is held");
    assert_eq!(busy_of(&one).key, LockKey::AllInstances(Mode::Shared));
    drop(all);
    let _web = take_now(&paths, [instance("web")]).expect("web");
    let every = take_now(&paths, [LockKey::AllInstances(Mode::Exclusive)]).expect_err("web");
    assert_eq!(busy_of(&every).key, LockKey::AllInstances(Mode::Exclusive));
}

#[test]
fn a_busy_key_gives_back_what_was_taken() {
    let folder = TempDir::new("locks-back");
    let paths = paths(&folder);
    let held = take_now(&paths, [instance("b")]).expect("b");
    let error = take_now(&paths, [instance("a"), instance("b")]).expect_err("b");
    assert_eq!(busy_of(&error).key, instance("b"));
    let _a = take_now(&paths, [instance("a")]).expect("a is free");
    drop(held);
}

#[test]
fn a_refusal_names_the_holder_only_while_it_holds() {
    let folder = TempDir::new("locks-label");
    let paths = paths(&folder);
    let _web = take_now(&paths, [instance("web")]).expect("web");
    let file = instance("web").file(&paths);
    let set = LockSet::new([instance("web")]);
    let holding = FakeLockKernel {
        flocks: vec![(std::process::id(), file, FlockMode::Write)],
    };
    let named = take(&paths, &set, &job(), Wait::No, &holding).expect_err("held");
    assert_eq!(
        named.message(),
        "'web' is being changed by instance start (job hs-job-x); try again when it is done."
    );
    let stale = take(&paths, &set, &job(), Wait::No, &FakeLockKernel::default()).expect_err("held");
    assert_eq!(
        stale.message(),
        "'web' is being changed by another command; try again when it is done."
    );
}

#[test]
fn the_texts_of_the_other_locks() {
    let update = Some("update".to_string());
    for (key, holder, text) in [
        (
            LockKey::Storage,
            update.clone(),
            "the storage is being changed by update; try again when it is done.",
        ),
        (
            LockKey::AllInstances(Mode::Exclusive),
            update,
            "all instances are being changed by update; try again when it is done.",
        ),
        (
            LockKey::AllInstances(Mode::Shared),
            None,
            "all instances are being changed by another command; try again when it is done.",
        ),
        (
            LockKey::AllInstances(Mode::Exclusive),
            None,
            "an instance is being changed by another command; try again when it is done.",
        ),
    ] {
        assert_eq!(Busy { key, holder }.to_string(), text);
    }
}

#[test]
fn all_wanted_names_the_first_instance_whose_label_is_current() {
    let folder = TempDir::new("locks-anyone");
    let paths = paths(&folder);
    let _held = take_now(&paths, [instance("b"), instance("c")]).expect("b and c");
    let set = LockSet::new([LockKey::AllInstances(Mode::Exclusive)]);
    let holding = FakeLockKernel {
        flocks: vec![(
            std::process::id(),
            instance("c").file(&paths),
            FlockMode::Write,
        )],
    };
    let refused = take(&paths, &set, &job(), Wait::No, &holding).expect_err("held");
    assert_eq!(busy_of(&refused).key, instance("c"));
    assert_eq!(
        refused.message(),
        "'c' is being changed by instance start (job hs-job-x); try again when it is done."
    );
}

#[test]
fn labels_are_removed_on_release_and_the_files_stay() {
    let folder = TempDir::new("locks-files");
    let paths = paths(&folder);
    let held = take_now(&paths, [LockKey::Storage, instance("web")]).expect("taken");
    let web = instance("web").file(&paths);
    let label = fs::read_to_string(paths.dir.join("instance/web.holder")).expect("label");
    assert_eq!(
        label,
        format!(
            "{}\ths-job-x\t20261203-120000-instance-start-abcd\tinstance start\n",
            std::process::id()
        )
    );
    assert!(paths.storage.with_extension("lock.holder").exists());
    assert!(!paths.dir.join("instance-all.holder").exists());
    drop(held);
    assert!(web.exists() && paths.storage.exists());
    assert!(!paths.dir.join("instance/web.holder").exists());
    assert!(!paths.storage.with_extension("lock.holder").exists());
}

#[test]
fn wait_takes_a_lock_freed_in_time() {
    let folder = TempDir::new("locks-wait");
    let paths = paths(&folder);
    let held = take_now(&paths, [instance("web")]).expect("web");
    let freeing = thread::spawn(move || {
        thread::sleep(Duration::from_secs(1));
        drop(held);
    });
    let set = LockSet::new([instance("web")]);
    let wait = Wait::UpTo(Duration::from_secs(3));
    assert!(take(&paths, &set, &job(), wait, &FakeKernel::default()).is_ok());
    freeing.join().expect("freed");
}

#[test]
fn wait_gives_up() {
    let folder = TempDir::new("locks-give-up");
    let paths = paths(&folder);
    let _web = take_now(&paths, [instance("web")]).expect("web");
    let set = LockSet::new([instance("web")]);
    let wait = Wait::UpTo(Duration::from_secs(1));
    let start = Instant::now();
    assert!(take(&paths, &set, &job(), wait, &FakeKernel::default()).is_err());
    assert!(start.elapsed() >= Duration::from_secs(1));
}

fn is_pool_change(error: &Error) -> bool {
    error
        .source()
        .is_some_and(|source| source.downcast_ref::<PoolChange>().is_some())
}

#[test]
fn a_timer_job_skips_at_once_while_a_pool_change_runs() {
    let folder = TempDir::new("locks-timer-admin");
    let paths = paths(&folder);
    let _storage = take_now(&paths, [LockKey::Storage]).expect("storage");
    fs::write(&paths.storage_admin, "").expect("the marker");
    let set = LockSet::new([LockKey::Storage]);
    let wait = Wait::Timer(Duration::from_secs(30));
    let start = Instant::now();
    let error = take(&paths, &set, &job(), wait, &FakeKernel::default()).expect_err("skipped");
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(is_pool_change(&error), "{error:?}");
    assert!(matches!(error, Error::Refused(_)));
    assert_eq!(
        error.message(),
        "A pool change (hs pool bulk) is running: nothing is changed this time."
    );
}

#[test]
fn a_timer_job_skips_when_a_pool_change_starts_while_it_waits() {
    // review of 5a: the marker is looked for on every round of the wait, not only at the first
    let folder = TempDir::new("locks-timer-later");
    let paths = paths(&folder);
    let _web = take_now(&paths, [instance("web")]).expect("web");
    let marker = paths.storage_admin.clone();
    let marking = thread::spawn(move || {
        thread::sleep(Duration::from_secs(1));
        fs::write(marker, "").expect("the marker");
    });
    let set = LockSet::new([instance("web")]);
    let wait = Wait::Timer(Duration::from_secs(30));
    let start = Instant::now();
    let error = take(&paths, &set, &job(), wait, &FakeKernel::default()).expect_err("skipped");
    marking.join().expect("marked");
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(is_pool_change(&error), "{error:?}");
}

#[test]
fn a_timer_job_takes_a_free_lock_even_while_a_pool_change_runs() {
    let folder = TempDir::new("locks-timer-free");
    let paths = paths(&folder);
    fs::write(&paths.storage_admin, "").expect("the marker");
    let set = LockSet::new([LockKey::Storage]);
    let wait = Wait::Timer(Duration::from_secs(1));
    assert!(take(&paths, &set, &job(), wait, &FakeKernel::default()).is_ok());
}

#[test]
fn a_timer_job_without_a_pool_change_gives_up_busy() {
    let folder = TempDir::new("locks-timer-busy");
    let paths = paths(&folder);
    let _web = take_now(&paths, [instance("web")]).expect("web");
    let set = LockSet::new([instance("web")]);
    let wait = Wait::Timer(Duration::from_secs(1));
    let error = take(&paths, &set, &job(), wait, &FakeKernel::default()).expect_err("busy");
    assert_eq!(busy_of(&error).key, instance("web"));
}

#[test]
fn bad_names_are_refused_before_a_path_is_built() {
    let (long, one_too_many) = ("a".repeat(1024 * 1024), "a".repeat(64));
    for bad in [
        "",
        ".",
        "..",
        "a/b",
        "-a",
        "a_b",
        "wéb",
        "a\nb",
        long.as_str(),
        one_too_many.as_str(),
    ] {
        let error = InstanceName::try_from(bad.to_string()).expect_err(bad);
        assert!(matches!(error, Error::Refused(_)), "{bad}");
    }
    assert_eq!(
        InstanceName::try_from("a\nb".to_string())
            .expect_err("bad")
            .message(),
        "'a?b' is not the name of an instance."
    );
    let longest = "a".repeat(63);
    for good in ["a", "web-1", "A9", longest.as_str()] {
        assert_eq!(name(good).as_str(), good);
    }
}

#[test]
fn dropping_held_releases_everything() {
    let folder = TempDir::new("locks-drop");
    let paths = paths(&folder);
    let keys = [LockKey::Storage, instance("a"), instance("b")];
    drop(take_now(&paths, keys.clone()).expect("taken"));
    let all = take_now(
        &paths,
        [LockKey::Storage, LockKey::AllInstances(Mode::Exclusive)],
    );
    assert!(all.is_ok());
    drop(all);
    assert!(take_now(&paths, keys).is_ok());
}

#[test]
fn an_empty_set_holds_nothing_and_makes_no_folder() {
    let folder = TempDir::new("locks-empty");
    let paths = paths(&folder);
    let held = take_now(&paths, []).expect("nothing");
    assert_eq!(format!("{held:?}"), "Held { locks: [] }");
    assert!(!paths.dir.exists());
}
