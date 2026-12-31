use super::super::tests::{MANIFEST, Steps, code_of, host};
use super::*;
use crate::system::fake::{FakePackageStore, FakeScripts};

fn newer_release(permissions: &[&str]) -> FakeScripts {
    FakeScripts {
        update: Some(UpdateFacts::Newer {
            tag: "v1.0.0-aaaaaaaa01234567".to_string(),
            seen: "abc".to_string(),
            permissions: permissions.iter().map(ToString::to_string).collect(),
        }),
        ..FakeScripts::default()
    }
}

fn installed() -> FakePackageStore {
    FakePackageStore {
        installed_from: Some("official".to_string()),
        ..FakePackageStore::default()
    }
}

fn input(confirm: Option<&str>) -> UpdateInput {
    UpdateInput {
        name: "files".to_string(),
        confirm: confirm.map(str::to_string),
    }
}

#[test]
fn the_plan_shows_the_changes_and_asks_for_the_name_only_for_new_permissions() {
    let host_of = |permissions| host(MANIFEST, newer_release(permissions), installed());
    let plain = PkgUpdate::plan(&input(None), &host_of(&[])).expect("plan");
    assert_eq!(plain.confirm, None);
    assert_eq!(plain.notes, ["changes of files to v1.0.0-aaaaaaaa01234567"]);
    let asking = PkgUpdate::plan(&input(None), &host_of(&["network"])).expect("plan");
    assert_eq!(asking.confirm.as_deref(), Some("files"));
}

#[test]
fn new_permissions_are_not_installed_without_the_name() {
    for typed in [None, Some("other")] {
        let store = installed();
        let changes = store.changes.clone();
        let host = host(MANIFEST, newer_release(&["network"]), store);
        let error =
            PkgUpdate::apply(&input(typed), &mut Steps::default(), &host).expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some("confirm.missing"));
        assert!(changes.calls().is_empty());
    }
}

#[test]
fn the_accepted_release_is_put_in_place() {
    let store = installed();
    let changes = store.changes.clone();
    let host = host(MANIFEST, newer_release(&["network"]), store);
    PkgUpdate::apply(&input(Some("files")), &mut Steps::default(), &host).expect("updated");
    assert!(
        changes
            .calls()
            .iter()
            .any(|call| call.starts_with("put_in_place files 1.0.0"))
    );
}

#[test]
fn a_current_copy_has_nothing_to_update() {
    let host = host(MANIFEST, FakeScripts::default(), installed());
    let error = PkgUpdate::plan(&input(None), &host).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.up-to-date"));
}
