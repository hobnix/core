use super::*;
use crate::Secret;
use crate::ops::CredentialName;
use crate::system::fake::{
    FakeKernel, FakePackageCatalog, FakePackageFolders, FakePackageStore, FakePackages,
    FakeScripts, FakeSystemd,
};
use crate::system::{Offer, RepositoryFiles};
use serde_json::json;

pub(in crate::ops::pkg) const MANIFEST: &str = "name = \"files\"\nversion = \"1.0.0\"\nkind = \"recipe\"\n\n[[events]]\nkind = \"done\"\nlevel = \"info\"\n\
                        payload = [\"a\", \"b\"]\nlabel = \"Done\"\nmeaning = \"It is done\"\n";

/// Records the steps of the job.
#[derive(Default)]
pub(in crate::ops::pkg) struct Steps(Vec<String>);

impl JobContext for Steps {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.0.push(text.to_string());
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, _name: CredentialName) -> Result<Secret> {
        Err(Error::failed("no password"))
    }
}

pub(in crate::ops::pkg) fn host(
    manifest: &str,
    scripts: FakeScripts,
    store: FakePackageStore,
) -> Host {
    let mut catalog = FakePackageCatalog::default();
    let entry = json!({
        "kind": "recipe", "version": "1.0.0", "requires_core": ">=1", "path": "recipes/files",
        "commit": "a".repeat(40), "tree": "sha256:0123456789",
    });
    catalog.offers.insert(
        "official".to_string(),
        Verdict::Accepted(vec![Offer {
            package: "files".to_string(),
            entry,
            unavailable: None,
            tag: None,
        }]),
    );
    let mut folders = FakePackageFolders::default();
    folders.files.insert(
        (
            "official".to_string(),
            "recipes/files".to_string(),
            "package.toml".to_string(),
        ),
        Verdict::Accepted(manifest.as_bytes().to_vec()),
    );
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
    .with_packages(Box::new(FakePackages {
        repositories: RepositoryFiles {
            defaults: Some(
                "[[repo]]\nname = \"official\"\nurl = \"u\"\nindex = \"i\"\n".to_string(),
            ),
            added: None,
        },
        ..FakePackages::default()
    }))
    .with_package_catalog(Box::new(catalog))
    .with_package_folders(Box::new(folders))
    .with_package_store(Box::new(store))
}

fn input() -> InstallInput {
    InstallInput {
        name: "files".to_string(),
        repo: None,
    }
}

pub(in crate::ops::pkg) fn code_of(error: &Error) -> Option<String> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<InstallRefusal>())
        .and_then(InstallRefusal::code)
        .map(str::to_string)
}

#[test]
fn the_release_is_checked_put_in_place_and_its_events_written() {
    let store = FakePackageStore::default();
    let changes = store.changes.clone();
    let host = host(MANIFEST, FakeScripts::default(), store);
    PkgInstall::apply(&input(), &mut Steps::default(), &host).expect("installed");
    assert_eq!(
        changes.calls(),
        [
            "clear_staging files".to_string(),
            format!(
                "put_in_place files 1.0.0 official {} v1.0.0-aaaaaaaa01234567",
                "a".repeat(40)
            ),
            "write_events files 3".to_string(),
        ]
    );
}

#[test]
fn a_copy_the_checks_refuse_is_removed_and_nothing_is_installed() {
    let store = FakePackageStore::default();
    let changes = store.changes.clone();
    let scripts = FakeScripts {
        stage_refusal: Some(("rows", Some("pkg.rows"))),
        ..FakeScripts::default()
    };
    let host = host(MANIFEST, scripts, store);
    let error = PkgInstall::apply(&input(), &mut Steps::default(), &host).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.rows"));
    assert_eq!(
        changes.calls(),
        ["clear_staging files", "clear_staging files"]
    );
}

#[test]
fn a_copy_from_another_repository_is_not_replaced() {
    let store = FakePackageStore {
        installed_from: Some("mine".to_string()),
        ..FakePackageStore::default()
    };
    let host = host(MANIFEST, FakeScripts::default(), store);
    let error = PkgInstall::plan(&input(), &host).expect_err("refused");
    assert_eq!(code_of(&error).as_deref(), Some("pkg.other-repo"));
}

#[test]
fn a_capability_is_left_to_the_script() {
    let manifest = MANIFEST.replace("\"recipe\"", "\"capability\"");
    let host = host(
        &manifest,
        FakeScripts::default(),
        FakePackageStore::default(),
    );
    let error = PkgInstall::plan(&input(), &host).expect_err("refused");
    assert_eq!(error.message(), "files: use hs pkg install files");
}

#[test]
fn an_event_is_one_line_with_dashes_for_what_is_not_said() {
    let manifest: toml::Table = MANIFEST.parse().expect("manifest");
    let text = events::text("files", &manifest).expect("events");
    assert_eq!(
        text.lines().last(),
        Some("pkg.files.done\tinfo\ta,b\tDone\t-\tIt is done\t-\t-\t-\t-\taudit")
    );
}
