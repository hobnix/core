use super::super::super::install::tests::{MANIFEST, Steps, code_of, host};
use super::*;
use crate::system::fake::{FakePackageStore, FakeScripts};

const PUBLIC: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl me@box";

fn input(name: &str, url: &str, key: Option<&str>, confirm: Option<&str>) -> AddInput {
    AddInput {
        name: name.to_string(),
        url: url.to_string(),
        key: key.map(str::to_string),
        confirm: confirm.map(str::to_string),
    }
}

fn a_host(store: FakePackageStore) -> Host {
    host(MANIFEST, FakeScripts::default(), store)
}

#[test]
fn the_plan_refuses_a_name_or_an_address_that_may_not_be_used() {
    let host = a_host(FakePackageStore::default());
    for (name, url, code) in [
        ("Mine", "https://x/repo", "name.invalid"),
        ("official", "https://x/repo", "pkg.repo-exists"),
        ("mine", "file:///tmp/repo", "pkg.repo-url-invalid"),
        ("mine", "https://x/../repo", "pkg.repo-url-invalid"),
    ] {
        let error = PkgRepoAdd::plan(&input(name, url, None, None), &host).expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some(code), "{name} {url}");
    }
    let plan = PkgRepoAdd::plan(&input("mine", "git@host:repo", None, None), &host).expect("plan");
    assert_eq!(plan.confirm.as_deref(), Some("mine"));
}

#[test]
fn nothing_is_written_without_the_name_or_a_key() {
    for (key, confirm, code) in [
        (Some(PUBLIC), None, "confirm.missing"),
        (None, Some("mine"), "pkg.key-invalid"),
        (Some("hello"), Some("mine"), "pkg.key-invalid"),
    ] {
        let store = FakePackageStore::default();
        let changes = store.changes.clone();
        let given = input("mine", "https://x/repo", key, confirm);
        let error =
            PkgRepoAdd::apply(&given, &mut Steps::default(), &a_host(store)).expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some(code));
        assert!(changes.calls().is_empty());
    }
}

#[test]
fn a_repository_that_cannot_be_read_is_not_kept() {
    let store = FakePackageStore::default();
    let changes = store.changes.clone();
    let given = input("mine", "https://x/repo", Some(PUBLIC), Some("mine"));
    let error =
        PkgRepoAdd::apply(&given, &mut Steps::default(), &a_host(store)).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.repo-unreadable"));
    let calls = changes.calls();
    assert!(calls.first().is_some_and(|call| {
        call.starts_with("write_signers mine release@mine namespaces=\"git\" ssh-ed25519 ")
    }));
    assert_eq!(
        calls.last().map(String::as_str),
        Some("forget_repository mine")
    );
}
