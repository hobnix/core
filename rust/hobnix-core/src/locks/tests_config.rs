//! The lock of a file of settings (ADR 0046 C2): last in the order, a file of its own, and no other lock waits for it.

use super::tests::{busy_of, instance, paths, take_now};
use super::*;
use crate::db::tests::TempDir;

#[test]
fn a_lock_of_a_settings_file_is_last_has_its_own_file_and_blocks_only_itself() {
    let (machine, first) = (
        LockKey::Config(ConfigFile::MachineToml),
        LockKey::Config(ConfigFile::FirstRun),
    );
    let set = LockSet::new([
        first.clone(),
        instance("a"),
        machine.clone(),
        LockKey::Storage,
    ]);
    let all = LockKey::AllInstances(Mode::Shared);
    assert_eq!(
        set.keys(),
        [
            LockKey::Storage,
            all,
            instance("a"),
            machine.clone(),
            first.clone()
        ]
    );
    let folder = TempDir::new("locks-config");
    let paths = paths(&folder);
    assert_eq!(machine.file(&paths), paths.dir.join("machine.toml"));
    let held = take_now(&paths, [machine.clone()]).expect("machine.toml");
    let error = take_now(&paths, [machine.clone()]).expect_err("taken");
    assert_eq!(busy_of(&error).key, machine);
    assert!(
        error
            .message()
            .starts_with("machine.toml is being changed by")
    );
    assert!(take_now(&paths, [first]).is_ok());
    assert!(take_now(&paths, [instance("web")]).is_ok());
    drop(held);
    assert!(take_now(&paths, [machine]).is_ok());
}
