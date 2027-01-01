use super::super::install::tests::{MANIFEST, Steps, code_of, host};
use super::*;
use crate::system::fake::{FakePackageStore, FakePackageTools, FakeScripts};

fn input(confirm: Option<&str>) -> RemoveInput {
    RemoveInput {
        name: "files".to_string(),
        confirm: confirm.map(str::to_string),
    }
}

fn installed() -> FakePackageStore {
    FakePackageStore {
        installed_from: Some("official".to_string()),
        manifest: Some(MANIFEST.to_string()),
        ..FakePackageStore::default()
    }
}

fn a_host(store: FakePackageStore, tools: FakePackageTools) -> Host {
    host(MANIFEST, FakeScripts::default(), store).with_package_tools(Box::new(tools))
}

#[test]
fn a_package_that_is_not_installed_cannot_be_removed() {
    let host = a_host(FakePackageStore::default(), FakePackageTools::default());
    let error = PkgRemove::plan(&input(None), &host).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.not-installed"));
}

#[test]
fn a_secret_in_the_closed_vault_keeps_the_package() {
    let tools = FakePackageTools {
        secrets: vec![KeptSecret {
            name: "key".to_string(),
            is_locked: true,
        }],
        ..FakePackageTools::default()
    };
    let error = PkgRemove::plan(&input(None), &a_host(installed(), tools)).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.remove-refused"));
}

#[test]
fn nothing_is_removed_without_the_name() {
    let (store, tools) = (installed(), FakePackageTools::default());
    let (stored, ran) = (store.changes.clone(), tools.changes.clone());
    let host = a_host(store, tools);
    for typed in [None, Some("other")] {
        let error =
            PkgRemove::apply(&input(typed), &mut Steps::default(), &host).expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some("confirm.missing"));
    }
    assert!(stored.calls().is_empty() && ran.calls().is_empty());
}

#[test]
fn the_package_its_secrets_and_its_marks_go() {
    let (store, tools) = (installed(), FakePackageTools::default());
    let (stored, ran) = (store.changes.clone(), tools.changes.clone());
    let host = a_host(store, tools);
    let plan = PkgRemove::plan(&input(None), &host).expect("plan");
    assert_eq!(plan.confirm.as_deref(), Some("files"));
    PkgRemove::apply(&input(Some("files")), &mut Steps::default(), &host).expect("removed");
    assert_eq!(
        stored.calls(),
        ["remove_package files", "forget_marks files"]
    );
    assert_eq!(
        ran.calls(),
        [
            "retire_options files",
            "unvendor files",
            "drop_secrets files",
            "refresh_options"
        ]
    );
}
