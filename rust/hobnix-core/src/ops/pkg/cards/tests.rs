use super::*;
use crate::system::fake::{FakePackageCatalog, FakePackageFolders, FakePackages};
use crate::system::{Offer, RepositoryFiles};
use serde_json::json;

const MANIFEST: &str = "name = \"a\"\nkind = \"recipe\"\ncategory = \"media\"\nicon = \"ph:film-strip\"\nneeds = [\"docker\", \"share\"]\n\n[app.uses]\nram_mb = 2048\ndisk_gb = 0\n";

fn index_entry(extra: &Value) -> Value {
    let mut entry = json!({
        "version": "1.0.0", "path": "recipes/a", "commit": "a".repeat(40),
        "tree": format!("sha256:{}", "0".repeat(64)),
    });
    if let (Some(fields), Some(more)) = (entry.as_object_mut(), extra.as_object()) {
        fields.extend(more.clone());
    }
    entry
}

fn offer(entry: Value, unavailable: Option<&str>, tag: Option<&str>) -> Offer {
    Offer {
        package: "a".to_string(),
        entry,
        unavailable: unavailable.map(str::to_string),
        tag: tag.map(str::to_string),
    }
}

/// The cards of one package in `official` (a default repository with an index) and in `home` (an added one, with tags).
fn cards(
    official: Option<Offer>,
    home: Option<Offer>,
    files: &[(&str, &str, Verdict<Vec<u8>>)],
) -> String {
    let mut catalog = FakePackageCatalog::default();
    let mut folders = FakePackageFolders::default();
    for (repository, path, content) in files {
        folders.files.insert(
            (
                repository.to_string(),
                path.to_string(),
                "package.toml".to_string(),
            ),
            content.clone(),
        );
    }
    for (name, found) in [("official", official), ("home", home)] {
        if let Some(found) = found {
            catalog
                .offers
                .insert(name.to_string(), Verdict::Accepted(vec![found]));
        }
    }
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        repositories: RepositoryFiles {
            defaults: Some(
                "[[repo]]\nname = \"official\"\nurl = \"u\"\nindex = \"i\"\n".to_string(),
            ),
            added: Some("[[repo]]\nname = \"home\"\nurl = \"v\"\n".to_string()),
        },
        ..FakePackages::default()
    }))
    .with_package_catalog(Box::new(catalog))
    .with_package_folders(Box::new(folders));
    PkgCards::read(&NoInput, &host).expect("cards").sys_lines()
}

fn manifest(text: &str) -> Verdict<Vec<u8>> {
    Verdict::Accepted(text.as_bytes().to_vec())
}

#[test]
fn a_card_shows_what_the_manifest_of_the_release_says() {
    let lines = cards(
        Some(offer(
            index_entry(&json!({"verified": "2026-11-30"})),
            None,
            None,
        )),
        None,
        &[("official", "recipes/a", manifest(MANIFEST))],
    );
    assert_eq!(
        lines,
        "a\tofficial\tmedia\tph:film-strip\t2026-11-30\tdocker,share\t2048\t-\tno\n"
    );
}

#[test]
fn the_verified_day_counts_only_for_the_official_repository_and_only_as_a_day() {
    let tagged = offer(
        json!({"path": "recipes/a", "verified": "2026-11-30"}),
        None,
        Some("v1.0.0"),
    );
    let lines = cards(
        Some(offer(
            index_entry(&json!({"verified": "yesterday"})),
            None,
            None,
        )),
        Some(tagged),
        &[
            ("official", "recipes/a", manifest(MANIFEST)),
            ("home", "recipes/a", manifest(MANIFEST)),
        ],
    );
    let days: Vec<&str> = lines
        .lines()
        .filter_map(|line| line.split('\t').nth(4))
        .collect();
    assert_eq!(days, ["-", "-"]);
    assert_eq!(lines.lines().count(), 2);
}

#[test]
fn a_manifest_that_cannot_be_had_gives_dashes_and_question_marks() {
    let gone = Verdict::Refused("the files do not match".to_string());
    let broken = manifest("name = ");
    for content in [gone, broken, manifest("")] {
        let lines = cards(
            Some(offer(index_entry(&json!({})), None, None)),
            None,
            &[("official", "recipes/a", content)],
        );
        assert_eq!(lines, "a\tofficial\t-\t-\t-\t?\t?\t?\t?\n");
    }
    let unavailable = offer(
        index_entry(&json!({})),
        Some("its commit could not be fetched: x"),
        None,
    );
    let lines = cards(
        Some(unavailable),
        None,
        &[("official", "recipes/a", manifest(MANIFEST))],
    );
    assert_eq!(lines, "a\tofficial\t-\t-\t-\t?\t?\t?\t?\n");
    for path in ["../x", "a b", ""] {
        let odd = offer(index_entry(&json!({"path": path})), None, None);
        let odd_lines = cards(Some(odd), None, &[("official", path, manifest(MANIFEST))]);
        assert_eq!(odd_lines, "a\tofficial\t-\t-\t-\t?\t?\t?\t?\n", "{path}");
    }
}

#[test]
fn a_repository_of_tags_is_read_at_its_tag() {
    let tagged = offer(json!({"path": "recipes/a"}), None, Some("v1.0.0"));
    let lines = cards(
        None,
        Some(tagged),
        &[("home", "recipes/a", manifest(MANIFEST))],
    );
    assert_eq!(
        lines,
        "a\thome\tmedia\tph:film-strip\t-\tdocker,share\t2048\t-\tno\n"
    );
}

#[test]
fn a_category_or_icon_in_the_wrong_shape_is_a_dash() {
    for (category, icon) in [
        ("Media", "ph:a-"),
        ("1x", "ph:A"),
        ("a_b", "ph:a--b"),
        ("a-", "x.svg.png"),
        ("", ".svg"),
    ] {
        let text = format!("category = \"{category}\"\nicon = \"{icon}\"\n");
        let lines = cards(
            Some(offer(index_entry(&json!({})), None, None)),
            None,
            &[("official", "recipes/a", manifest(&text))],
        );
        let cells: Vec<&str> = lines.trim_end().split('\t').collect();
        assert_eq!(
            cells.get(2).copied(),
            if category == "a-" {
                Some("a-")
            } else {
                Some("-")
            },
            "{category}"
        );
        assert_eq!(cells.get(3), Some(&"-"), "{icon}");
    }
    let text = "icon = \"logo-1.svg\"\n";
    let lines = cards(
        Some(offer(index_entry(&json!({})), None, None)),
        None,
        &[("official", "recipes/a", manifest(text))],
    );
    assert!(lines.contains("\tlogo-1.svg\t"));
}

#[test]
fn what_a_manifest_states_it_needs_is_told_or_marked_unknown() {
    let table = |text: &str| declared::declared(&text.parse::<Table>().expect("toml"));
    assert_eq!(
        table("kind = \"recipe\"\nname = \"a\"\n"),
        ["-", "-", "-", "no"]
    );
    assert_eq!(
        table("kind = \"extension\"\nneeds = [\"Bad\"]\n"),
        ["-", "-", "-", "no"]
    );
    assert_eq!(
        table("kind = \"recipe\"\nneeds = [\"Bad\"]\n"),
        ["?", "-", "-", "no"]
    );
    assert_eq!(
        table("kind = \"recipe\"\nneeds = \"docker\"\n"),
        ["?", "-", "-", "no"]
    );
    assert_eq!(
        table(
            "kind = \"recipe\"\nneeds = [\"a\",\"b\",\"c\",\"d\",\"e\",\"f\",\"g\",\"h\",\"i\",\"j\",\"k\"]\n"
        ),
        ["?", "-", "-", "no"]
    );
    assert_eq!(
        table("kind = \"recipe\"\nneeds = []\n"),
        ["-", "-", "-", "no"]
    );
    assert_eq!(
        table("[app.uses]\nram_mb = 10000000\ndisk_gb = 10000001\ngpu = true\n"),
        ["-", "10000000", "?", "yes"]
    );
    assert_eq!(
        table("[app.uses]\nram_mb = -1\ndisk_gb = true\n"),
        ["-", "?", "?", "no"]
    );
    assert_eq!(
        table("[app.uses]\nram_mb = 1.5\ndisk_gb = \"3\"\n"),
        ["-", "?", "?", "no"]
    );
    assert_eq!(table("uses = [\"gpu\"]\n"), ["-", "-", "-", "yes"]);
    assert_eq!(
        table("uses = [\"net\"]\n[app]\nuses = 3\n"),
        ["-", "-", "-", "no"]
    );
}

#[test]
fn a_field_with_a_tab_or_a_control_character_stays_in_its_column() {
    let text = "icon = \"ph:a\"\ncategory = \"a\"\n";
    let mut entry = index_entry(&json!({}));
    entry["verified"] = json!("2026-01-01\t");
    let lines = cards(
        Some(offer(entry, None, None)),
        None,
        &[("official", "recipes/a", manifest(text))],
    );
    assert_eq!(lines.lines().count(), 1);
    assert_eq!(
        lines.lines().next().map(|line| line.split('\t').count()),
        Some(9)
    );
}
