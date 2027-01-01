use super::super::super::install::tests::{MANIFEST, Steps, code_of, host};
use super::*;
use crate::system::fake::{FakePackageStore, FakeScripts};

fn input(name: &str, confirm: Option<&str>) -> RemoveInput {
    RemoveInput {
        name: name.to_string(),
        confirm: confirm.map(str::to_string),
    }
}

#[test]
fn a_default_repository_and_an_unknown_one_stay() {
    let store = FakePackageStore::default();
    let changes = store.changes.clone();
    let host = host(MANIFEST, FakeScripts::default(), store);
    for (name, code) in [
        ("official", "pkg.repo-default"),
        ("other", "pkg.repo-unknown"),
    ] {
        let error = PkgRepoRemove::apply(&input(name, Some(name)), &mut Steps::default(), &host)
            .expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some(code));
    }
    assert!(changes.calls().is_empty());
}
