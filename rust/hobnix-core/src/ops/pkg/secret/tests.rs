use super::super::install::tests::{MANIFEST, Steps, code_of, host};
use super::*;
use crate::system::fake::{FakePackageStore, FakePackageTools, FakeScripts};

fn input(secret: &str) -> SecretInput {
    SecretInput {
        package: "files".to_string(),
        secret: secret.to_string(),
    }
}

fn a_host(tools: FakePackageTools) -> Host {
    host(
        MANIFEST,
        FakeScripts::default(),
        FakePackageStore::default(),
    )
    .with_package_tools(Box::new(tools))
}

fn declared(vault: &str) -> FakePackageTools {
    FakePackageTools {
        facts: Some(SecretFacts {
            kind: "line".to_string(),
            is_set: true,
            vault: vault.to_string(),
        }),
        ..FakePackageTools::default()
    }
}

#[test]
fn the_plan_refuses_what_cannot_be_set() {
    for (tools, secret, code) in [
        (declared("open"), "Token", "name.invalid"),
        (FakePackageTools::default(), "token", "pkg.secret-unknown"),
        (declared("closed"), "token", "vault.locked"),
    ] {
        let error = PkgSecretSet::plan(&input(secret), &a_host(tools)).expect_err("refused");
        assert_eq!(code_of(&error).as_deref(), Some(code));
    }
    let plan = PkgSecretSet::plan(&input("api_key"), &a_host(declared("none"))).expect("plan");
    assert_eq!(plan.notes.len(), 3);
}

#[test]
fn a_job_without_the_value_stores_nothing() {
    let tools = declared("open");
    let ran = tools.changes.clone();
    // the steps of the tests hand out no password
    let error = PkgSecretSet::apply(&input("token"), &mut Steps::default(), &a_host(tools));
    assert!(error.is_err());
    assert!(ran.calls().is_empty());
}
