use super::*;
use crate::system::RepositoryFiles;
use crate::system::fake::{FakePackageCatalog, FakePackages};
use serde_json::json;

fn offer(package: &str, entry: Value, unavailable: Option<&str>) -> Offer {
    Offer {
        package: package.to_string(),
        entry,
        unavailable: unavailable.map(str::to_string),
        tag: None,
    }
}

fn copy(name: &str, is_folder: bool, manifest: Option<&str>) -> InstalledCopy {
    InstalledCopy {
        name: name.to_string(),
        is_folder,
        manifest: manifest.map(str::to_string),
    }
}

fn market(installed: &str, copies: Vec<InstalledCopy>, offers: Vec<Offer>) -> String {
    let mut catalog = FakePackageCatalog::default();
    catalog
        .offers
        .insert("official".to_string(), Verdict::Accepted(offers));
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        installed: Some(installed.to_string()),
        copies,
        repositories: RepositoryFiles {
            defaults: Some(
                "[[repo]]\nname = \"official\"\nurl = \"u\"\nindex = \"i\"\n".to_string(),
            ),
            added: None,
        },
        ..FakePackages::default()
    }))
    .with_package_catalog(Box::new(catalog));
    PkgMarket::read(&NoInput, &host)
        .expect("market")
        .sys_lines()
}

fn entry(version: &str, requires: &str) -> Value {
    json!({"kind": "recipe", "version": version, "requires_core": requires, "meta": {"title": "T"}})
}

#[test]
fn a_package_is_new_current_an_update_or_waits() {
    let installed = "[package.b]\nversion = \"1.0.0\"\nrepo = \"official\"\n\n[package.c]\nversion = \"1.9.0\"\nrepo = \"official\"\n";
    let lines = market(
        installed,
        vec![copy("b", true, None), copy("c", true, None)],
        vec![
            offer("a", entry("1.0.0", ">=1"), None),
            offer("b", entry("1.0.0", ">=1"), None),
            offer("c", entry("1.10.0", ">=1"), None),
            offer("d", entry("1.0.0", ">=99"), None),
        ],
    );
    let states: Vec<&str> = lines
        .lines()
        .filter_map(|line| line.split('\t').nth(5))
        .collect();
    assert_eq!(states, ["new", "current", "update", "waits"]);
}

#[test]
fn a_withdrawn_release_is_shown_only_when_it_is_installed() {
    let mut yanked = entry("2.0.0", ">=1");
    yanked["yanked"] = json!(true);
    let installed = "[package.b]\nversion = \"1.0.0\"\n";
    let lines = market(
        installed,
        vec![copy("b", true, None)],
        vec![offer("a", yanked.clone(), None), offer("b", yanked, None)],
    );
    assert_eq!(
        lines,
        "b\trecipe\tofficial\t2.0.0\t1.0.0\tcurrent\tno\tgeneric\tT\n"
    );
}

#[test]
fn an_unavailable_package_is_shown_with_its_reason_when_installed() {
    let installed = "[package.b]\nversion = \"1.0.0\"\n";
    let lines = market(
        installed,
        vec![copy("b", true, None)],
        vec![
            offer(
                "a",
                entry("1.0.0", ">=1"),
                Some("its commit could not be fetched: x"),
            ),
            offer(
                "b",
                entry("1.1.0", ">=1"),
                Some("its commit could not be fetched: x"),
            ),
        ],
    );
    assert_eq!(
        lines,
        "b\trecipe\tofficial\t1.1.0\t1.0.0\tcurrent\tno\tgeneric\tT (update not available: its commit could not be fetched: x)\n"
    );
}

#[test]
fn a_copy_no_repository_lists_is_an_orphan_and_a_hidden_entry_is_not() {
    let installed = "[package.gone]\nversion = \"0.5.0\"\nrepo = \"official\"\n";
    let lines = market(
        installed,
        vec![copy(".hidden", true, None), copy("gone", true, None)],
        Vec::new(),
    );
    assert_eq!(lines, "gone\t?\tofficial\t-\t0.5.0\torphan\tno\t-\t-\n");
}

#[test]
fn a_copy_beyond_this_core_is_named_in_the_title() {
    let manifest = "requires_core = \">=1\"\nrequires_core_max = 5\n";
    let lines = market(
        "[package.b]\nversion = \"1.0.0\"\n",
        vec![copy("b", true, Some(manifest))],
        vec![offer("b", entry("1.0.0", ">=1"), None)],
    );
    assert!(
        lines.ends_with("works up to core API level 5)\n"),
        "{lines}"
    );
}

#[test]
fn no_field_adds_a_column_or_a_line() {
    assert_eq!(tsv_row(&["a\tb", "c\nd", "e\u{85}f"]), "a b\tc?d\te?f\n");
}
