use super::*;
use crate::system::fake::{FakePackageCatalog, FakePackages};
use crate::system::{Offer, RepositoryFiles};
use serde_json::json;

fn offer(package: &str, entry: Value) -> Offer {
    Offer {
        package: package.to_string(),
        entry,
        unavailable: None,
        tag: None,
    }
}

fn lines(catalog: FakePackageCatalog, installed: Option<&str>) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        installed: installed.map(str::to_string),
        repositories: RepositoryFiles {
            defaults: Some("[[repo]]\nname = \"official\"\nurl = \"u\"\nindex = \"i\"\n\n[[repo]]\nname = \"zeta\"\nurl = \"u\"\n".to_string()),
            added: None,
        },
        ..FakePackages::default()
    }))
    .with_package_catalog(Box::new(catalog));
    PkgAvailable::read(&NoInput, &host)
        .expect("read")
        .sys_lines()
}

fn catalog() -> FakePackageCatalog {
    let mut catalog = FakePackageCatalog::default();
    catalog.offers.insert(
        "official".to_string(),
        Verdict::Accepted(vec![
            offer(
                "zoraxy",
                json!({"kind": "recipe", "version": "1.2.0", "yanked": false}),
            ),
            offer(
                "arr",
                json!({"kind": "recipe", "version": "0.3.0", "yanked": true}),
            ),
            offer(
                "ntfy",
                json!({"kind": "extension", "version": "2.0.0", "yanked": false}),
            ),
        ]),
    );
    catalog.offers.insert(
        "zeta".to_string(),
        Verdict::Accepted(vec![offer("ntfy", json!({"version": "9.0.0"}))]),
    );
    catalog
}

#[test]
fn packages_are_sorted_by_name_and_a_withdrawn_one_is_left_out() {
    assert_eq!(
        lines(catalog(), None),
        "official\tntfy\textension\t2.0.0\t-\nzeta\tntfy\t?\t9.0.0\t-\nofficial\tzoraxy\trecipe\t1.2.0\t-\n"
    );
}

#[test]
fn the_installed_version_is_shown() {
    let installed = "[package.zoraxy]\nversion = \"1.0.0\"\n";
    assert!(lines(catalog(), Some(installed)).contains("official\tzoraxy\trecipe\t1.2.0\t1.0.0\n"));
}

#[test]
fn a_repository_that_is_refused_offers_nothing() {
    let mut catalog = catalog();
    catalog
        .offers
        .insert("official".to_string(), Verdict::Refused("x".to_string()));
    assert_eq!(lines(catalog, None), "zeta\tntfy\t?\t9.0.0\t-\n");
}
