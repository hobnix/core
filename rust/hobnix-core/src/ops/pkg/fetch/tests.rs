use super::super::install::tests::{MANIFEST, Steps, code_of, host};
use super::*;
use crate::system::fake::{FakePackageStore, FakeScripts};

fn input(repo: Option<&str>) -> FetchInput {
    FetchInput {
        repo: repo.map(str::to_string),
    }
}

fn a_host() -> Host {
    host(
        MANIFEST,
        FakeScripts::default(),
        FakePackageStore::default(),
    )
}

#[test]
fn the_plan_names_the_repositories_and_refuses_one_that_is_not_there() {
    let plan = PkgFetch::plan(&input(None), &a_host()).expect("plan");
    assert_eq!(plan.facts.repositories, ["official"]);
    let error = PkgFetch::plan(&input(Some("other")), &a_host()).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.repo-unknown"));
}

#[test]
fn a_repository_that_cannot_be_read_fails_the_job_with_its_reason() {
    // the fake catalog reaches no repository
    let error =
        PkgFetch::apply(&input(None), &mut Steps::default(), &a_host()).expect_err("failed");
    assert_eq!(error.message(), "official: it cannot be reached");
}
