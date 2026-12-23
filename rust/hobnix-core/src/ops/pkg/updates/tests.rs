use super::*;
use crate::system::fake::{FakePackageCatalog, FakePackages};
use crate::system::{Offer, RepositoryFiles};
use serde_json::json;

fn levels(core: u64, nix: u64) -> ApiLevels {
    ApiLevels { core, nix }
}

#[test]
fn a_release_that_needs_a_newer_core_waits() {
    let entry = json!({"requires_core": ">=12"});
    assert_eq!(waits_for(&entry, levels(11, 1)), "core API level 12");
    assert_eq!(waits_for(&entry, levels(12, 1)), "");
}

#[test]
fn a_release_up_to_a_lower_level_waits_for_a_release() {
    let entry = json!({"requires_core": ">=3", "requires_core_max": 5});
    assert_eq!(
        waits_for(&entry, levels(11, 1)),
        "a release for core API level 11 (it works up to 5)"
    );
    // an upper bound below the lower one is malformed: no range, nothing waits
    let bad = json!({"requires_core": ">=7", "requires_core_max": 5});
    assert_eq!(waits_for(&bad, levels(11, 1)), "");
    let flag = json!({"requires_core": ">=3", "requires_core_max": true});
    assert_eq!(waits_for(&flag, levels(11, 1)), "");
}

#[test]
fn the_nix_level_decides_alone_when_the_core_fits() {
    let entry = json!({"requires_core": ">=1", "requires_nix_api": 2});
    assert_eq!(waits_for(&entry, levels(11, 1)), "Nix API level 2");
    assert_eq!(waits_for(&entry, levels(11, 2)), "");
}

#[test]
fn versions_compare_number_by_number() {
    assert!(version_key("1.10.0").expect("key") > version_key("1.9.0").expect("key"));
    assert!(version_key("2.0.0").expect("key") > version_key("2.0").expect("key"));
    assert!(version_key("1.x.0").is_err());
}

fn host(installed: &str, offers: Vec<Offer>) -> Host {
    let mut catalog = FakePackageCatalog::default();
    catalog
        .offers
        .insert("official".to_string(), Verdict::Accepted(offers));
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        installed: Some(installed.to_string()),
        repositories: RepositoryFiles {
            defaults: Some(
                "[[repo]]\nname = \"official\"\nurl = \"u\"\nindex = \"i\"\n".to_string(),
            ),
            added: None,
        },
        ..FakePackages::default()
    }))
    .with_package_catalog(Box::new(catalog))
}

fn offer(package: &str, version: &str, requires: &str) -> Offer {
    Offer {
        package: package.to_string(),
        entry: json!({"version": version, "requires_core": requires, "yanked": false}),
        unavailable: None,
        tag: None,
    }
}

#[test]
fn an_update_from_a_repository_is_listed_or_waits() {
    let installed = "[package.a]\nversion = \"1.0.0\"\nrepo = \"official\"\n\n[package.b]\nversion = \"1.0.0\"\nrepo = \"official\"\n";
    let host = host(
        installed,
        vec![offer("a", "1.1.0", ">=1"), offer("b", "2.0.0", ">=99")],
    );
    let rows = |waits| {
        PkgUpdates::read(&UpdatesInput { waits }, &host)
            .expect("read")
            .sys_lines()
    };
    assert_eq!(rows(false), "a\t1.0.0\t1.1.0\n");
    assert_eq!(rows(true), "b\t2.0.0\tcore API level 99\n");
}
