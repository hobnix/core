use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::{FakeChangelog, FakeGit, FakeMachine};
use std::collections::BTreeMap;

fn entry_text(date: &str, kind: &str, title: &str) -> String {
    format!("date = \"{date}\"\ntype = \"{kind}\"\ntitle = \"{title}\"\n")
}

fn changelog(entries: &[(&str, Option<String>)], guides: &[(&str, &str)]) -> FakeChangelog {
    FakeChangelog {
        entries: entries
            .iter()
            .map(|(name, text)| ((*name).to_string(), text.clone()))
            .collect(),
        guides: guides
            .iter()
            .map(|(name, text)| ((*name).to_string(), (*text).to_string()))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn run(
    input: &serde_json::Value,
    git: FakeGit,
    stamp: &[(&str, &str)],
    log: FakeChangelog,
) -> Result<String> {
    let machine = FakeMachine {
        stamp: stamp
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect(),
        ..FakeMachine::default()
    };
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_git(Box::new(git))
    .with_machine(Box::new(machine))
    .with_changelog(Box::new(log));
    let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
    let operation = find("changes list").expect("the operation");
    operation
        .call(&requester, input, &host)
        .map(|answer| answer.sys_lines().to_string())
}

fn three() -> FakeChangelog {
    changelog(
        &[
            (
                "2026-12-01-b-fix.toml",
                Some(entry_text("2026-12-01", "fix", "Second")),
            ),
            (
                "2026-12-01-a-feature.toml",
                Some(entry_text("2026-12-01", "feature", "First")),
            ),
            (
                "2026-11-30-old.toml",
                Some(entry_text("2026-11-30", "change", "Old")),
            ),
            (
                "2026-12-02-broken.toml",
                Some("date = \"2026-12-02\"\n".to_string()),
            ),
            ("README.md", Some("x".to_string())),
        ],
        &[],
    )
}

#[test]
fn every_entry_newest_first_by_date_then_id_and_the_broken_ones_left_out() {
    let found = run(
        &serde_json::json!({"all": true}),
        FakeGit::default(),
        &[],
        three(),
    )
    .expect("lines");
    assert_eq!(
        found,
        "range\t-\t-\tall\n\
         entry\t2026-12-01-b-fix\t2026-12-01\tfix\tSecond\t-\t-\n\
         entry\t2026-12-01-a-feature\t2026-12-01\tfeature\tFirst\t-\t-\n\
         entry\t2026-11-30-old\t2026-11-30\tchange\tOld\t-\t-\n"
    );
    let since = run(
        &serde_json::json!({"since": "2026-12-01"}),
        FakeGit::default(),
        &[],
        three(),
    )
    .expect("lines");
    assert!(since.starts_with("range\t2026-12-01\t-\tsince\n"));
    assert_eq!(since.lines().count(), 3);
    let counted = run(
        &serde_json::json!({"all": true, "count": true}),
        FakeGit::default(),
        &[],
        three(),
    )
    .expect("lines");
    assert_eq!(counted, "3\n");
}

#[test]
fn without_a_base_the_ten_newest_come_and_with_one_only_the_files_added_since() {
    let git = FakeGit {
        checkout: true,
        head: Some("bbbbbbb".to_string()),
        commits: BTreeMap::from([("aaaaaaa^".to_string(), "x".to_string())]),
        ..FakeGit::default()
    };
    let newest = run(&serde_json::json!({}), git.clone(), &[], three()).expect("lines");
    assert!(newest.starts_with("range\t-\tbbbbbbb\tnewest\n"));
    assert_eq!(newest.lines().count(), 4);
    let git = FakeGit {
        commits: BTreeMap::from([
            ("aaaaaaa".to_string(), "aaaaaaa".to_string()),
            ("ccccccc".to_string(), "ccccccc".to_string()),
        ]),
        added: BTreeMap::from([(
            ("aaaaaaa".to_string(), "bbbbbbb".to_string()),
            vec![
                "docs/changelog/2026-12-01-b-fix.toml".to_string(),
                "docs/other/x.toml".to_string(),
                "docs/changelog/missing.toml".to_string(),
            ],
        )]),
        ..git
    };
    let added = run(
        &serde_json::json!({}),
        git.clone(),
        &[("prev", "aaaaaaa")],
        three(),
    )
    .expect("lines");
    assert_eq!(
        added,
        "range\taaaaaaa\tbbbbbbb\tupdate\nentry\t2026-12-01-b-fix\t2026-12-01\tfix\tSecond\t-\t-\n"
    );
    let from = run(
        &serde_json::json!({"from": "aaaaaaa"}),
        git.clone(),
        &[],
        three(),
    )
    .expect("lines");
    assert!(from.starts_with("range\taaaaaaa\tbbbbbbb\tfrom\n"));
    // after a rolled back update the end is the revision the stamp says is running
    let running = run(
        &serde_json::json!({}),
        git,
        &[("prev", "aaaaaaa"), ("rev", "ccccccc")],
        three(),
    )
    .expect("lines");
    assert!(
        running.starts_with("range\taaaaaaa\tccccccc\tupdate\n"),
        "{running}"
    );
}

#[test]
fn a_date_that_does_not_exist_or_a_name_that_is_no_commit_is_refused() {
    for input in [
        serde_json::json!({"since": "2026-02-30"}),
        serde_json::json!({"since": "26-1-1"}),
        serde_json::json!({"since": "2026-13-01"}),
        serde_json::json!({"from": "xyz"}),
        serde_json::json!({"from": "abc12"}),
        serde_json::json!({"from": "ABCDEF1"}),
        serde_json::json!({"bogus": 1}),
    ] {
        let error = run(&input, FakeGit::default(), &[], three()).expect_err("refused");
        assert_eq!(error.exit_code(), 1, "{input}");
    }
    assert!(
        run(
            &serde_json::json!({"since": "2024-02-29"}),
            FakeGit::default(),
            &[],
            three()
        )
        .is_ok()
    );
}

fn parsed(name: &str, text: &str, guides: &[(&str, &str)]) -> Option<Entry> {
    parse(name, text, &changelog(&[], guides))
}

#[test]
fn an_entry_that_breaks_a_rule_is_skipped() {
    let good = entry_text("2026-12-01", "fix", "Title");
    assert!(parsed("2026-12-01-x.toml", &good, &[]).is_some());
    let cases = [
        ("2026-12-01-X.toml", good.clone()),
        ("20261201-x.toml", good.clone()),
        (
            "2026-12-01-x.toml",
            entry_text("2026-12-02", "fix", "Title"),
        ),
        (
            "2026-12-01-x.toml",
            entry_text("2026-12-01", "bug", "Title"),
        ),
        ("2026-12-01-x.toml", entry_text("2026-12-01", "fix", "")),
        (
            "2026-12-01-x.toml",
            entry_text("2026-12-01", "fix", &"t".repeat(101)),
        ),
        ("2026-12-01-x.toml", format!("{good}extra = \"x\"\n")),
        ("2026-12-01-x.toml", format!("{good}body = 5\n")),
        ("2026-12-01-x.toml", format!("{good}body = \"a\\tb\"\n")),
        (
            "2026-12-01-x.toml",
            format!("{good}body = \"{}\"\n", "b".repeat(1001)),
        ),
        ("2026-12-01-x.toml", format!("{good}body = \"a\\u2028b\"\n")),
        ("2026-12-01-x.toml", "not toml [[[".to_string()),
        (
            "2026-02-30-x.toml",
            entry_text("2026-02-30", "fix", "Title"),
        ),
    ];
    for (name, text) in cases {
        assert!(parsed(name, &text, &[]).is_none(), "{name}: {text}");
    }
    let title_break = "date = \"2026-12-01\"\ntype = \"fix\"\ntitle = \"a\\nb\"\n";
    assert!(parsed("2026-12-01-x.toml", title_break, &[]).is_none());
    let body_newline = format!("{good}body = \"one\\n\\nTwo\\t\"\n");
    assert!(parsed("2026-12-01-x.toml", &body_newline, &[]).is_none());
}

#[test]
fn a_body_is_on_one_line_and_docs_need_their_guide_and_heading() {
    let guides = [(
        "operations",
        "# Operations\n\n## Run a public edge node\n###### Deep ##\n####### too deep\n",
    )];
    let with = |docs: &str| {
        format!(
            "date = \"2026-12-01\"\ntype = \"fix\"\ntitle = \"T\"\ndocs = \"{docs}\"\nbody = \"  one\\n\\ntwo  \"\n"
        )
    };
    let entry = parsed(
        "2026-12-01-x.toml",
        &with("operations#run-a-public-edge-node"),
        &guides,
    )
    .expect("valid");
    assert_eq!(
        row(&entry),
        "entry\t2026-12-01-x\t2026-12-01\tfix\tT\toperations#run-a-public-edge-node\tone\\n\\ntwo"
    );
    assert!(parsed("2026-12-01-x.toml", &with("operations"), &guides).is_some());
    assert!(parsed("2026-12-01-x.toml", &with("operations#deep"), &guides).is_some());
    for bad in [
        "operations#nope",
        "missing",
        "Operations",
        "operations#",
        "#x",
        "operations#too-deep",
        "",
    ] {
        assert!(
            parsed("2026-12-01-x.toml", &with(bad), &guides).is_none(),
            "{bad}"
        );
    }
}
