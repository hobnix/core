use super::*;
use crate::api::Tier;
use crate::ops::Role;
use serde::Deserialize;

fn reads() -> Reads {
    Reads::core().unwrap()
}

fn changes() -> Changes {
    Changes::core().unwrap()
}

#[test]
fn every_core_entry_loads_and_has_its_tier() {
    let reads = reads();
    assert!(reads.entries().len() > 140);
    // ADR 0039 rule 2 (D1): of the reads only the job reads are public; every area of the changes is internal
    for read in reads.entries() {
        let jobs = read.words.first().is_some_and(|word| word == "jobs");
        assert_eq!(read.tier == Tier::Public, jobs, "{:?}", read.words);
    }
    let changes = changes();
    assert!(changes.areas().len() > 30);
    assert!(
        changes
            .areas()
            .iter()
            .all(|area| area.tier == Tier::Internal)
    );
}

#[test]
fn a_lookahead_becomes_a_check() {
    let dots = Pattern::new(r"^(?!.*\.\.)/[A-Za-z0-9._/-]{0,200}$").unwrap();
    assert!(dots.is_match("/srv/a.b"));
    assert!(!dots.is_match("/srv/../etc"));
    assert!(!dots.is_match("/a..b"));
    let bind = Pattern::new(r"^(fast|shares|sensitive):[A-Za-z0-9][A-Za-z0-9._-]{0,60}:(?!.*\.\.)/[A-Za-z0-9._/-]{0,200}(:ro)?$").unwrap();
    assert!(
        bind.is_match("shares:a..b:/x:ro"),
        "only the part after the lookahead is checked"
    );
    assert!(!bind.is_match("shares:media:/x/../y"));
    let segment =
        Pattern::new(r"^(?!.*(^|/)\.\.(/|$))(shares|sensitive)(/[^/\x00-\x1f]{1,255}){0,20}$")
            .unwrap();
    assert!(segment.is_match("shares/a..b/c"));
    assert!(!segment.is_match("shares/../c"));
    assert!(!segment.is_match("shares/c/.."));
    for bad in [
        r"^(?=a)a$",
        r"^a(?!.*(^|/)\.\.(/|$))b$",
        r"^(?<!a)b$",
        r"^(?!.*\.\.)a(?!b)$",
        // inside a group: Python takes none of "ac", "ab.." and "../a/" (#1562)
        r"^(a(?!.*\.\.)b|c)$",
        r"^(a(?!.*\.\.)b)[.]*$",
        r"^((?!.*\.\.)[a-z.]+/)+$",
        // a `|` at the top level: Python ends the lookahead's branch there, so it takes "c" but never "ac"
        r"^a(?!.*\.\.)b|c$",
        r"^a|(?!.*\.\.)b$",
        // verbose mode: `#)` is a comment, so the lookahead below stands inside `(...)+` and Python refuses "../a/"
        "(?x)^(#)\n(?!.*\\.\\.)[a-z.]+/#(\n)+$",
        r"(?x)^a$",
        r"(?s-x:a)",
    ] {
        assert!(Pattern::new(bad).is_err(), "{bad}");
    }
    let class = Pattern::new(r"^[()\]](?!.*\.\.)[a-z.]*$").unwrap();
    assert!(class.is_match("(a.b"), "brackets in a class are no group");
    assert!(!class.is_match("]a..b"));
}

#[test]
fn perl_classes_are_the_ones_of_python() {
    let word = Pattern::new(r"^\w+$").unwrap();
    for taken in ["a_1", "é", "Ⅻ", "²", "中"] {
        assert!(word.is_match(taken), "{taken}");
    }
    for refused in ["a\u{200D}", "e\u{301}", "a\u{203F}", "a-b"] {
        assert!(!word.is_match(refused), "{refused:?}");
    }
    assert!(Pattern::new(r"^[\W]$").unwrap().is_match("\u{301}"));
    assert!(Pattern::new(r"^\\w$").unwrap().is_match(r"\w"));
    let digit = Pattern::new(r"^\d\D$").unwrap();
    assert!(digit.is_match("٣x"));
    assert!(!digit.is_match("²x"));
    let space = Pattern::new(r"^\s\S$").unwrap();
    assert!(space.is_match("\u{1C}x"));
    assert!(!space.is_match("\u{180E}x"));
}

#[test]
fn a_pattern_matches_the_whole_value() {
    let pattern = Pattern::new("ssh-ed25519 [A-Za-z0-9+/]{4}").unwrap();
    assert!(pattern.is_match("ssh-ed25519 abcd"));
    assert!(!pattern.is_match("x ssh-ed25519 abcd"));
    assert!(!pattern.is_match("ssh-ed25519 abcd\n"));
    let name = Pattern::new(r"^\w[\w .'-]{0,63}$").unwrap();
    assert!(name.is_match("Jürgen Müller"));
}

#[test]
fn a_read_takes_its_arguments_and_query_in_order() {
    let reads = reads();
    let (read, argv) = reads
        .resolve(
            &["event", "list"],
            &[("source", "job"), ("n", "20"), ("other", "x")],
        )
        .unwrap();
    assert_eq!(read.words, ["event", "list"]);
    assert_eq!(argv, ["event", "list", "20", "--source", "job"]);
    assert!(reads.resolve(&["event", "list"], &[("n", "x")]).is_none());
    assert!(
        reads.resolve(&["ct", "bindings"], &[]).is_none(),
        "an argument is missing"
    );
    assert!(
        reads
            .resolve(&["ct", "bindings", "web", "x"], &[])
            .is_none(),
        "one too many"
    );
    assert!(reads.resolve(&["nothing"], &[]).is_none());
    let (_, parity) = reads
        .resolve(&["share", "parity", "state", "media"], &[])
        .unwrap();
    assert_eq!(parity, ["share", "parity", "state", "media"]);
}

#[test]
fn a_change_has_one_of_the_shapes_of_its_area() {
    let changes = changes();
    assert_eq!(
        changes.check("jobs", &["stop", "hs-bulk-sync.service"]),
        Some(Hit::default())
    );
    let answer = [
        "answer",
        "20261204-120000-backup-abcd",
        "--seq",
        "1",
        "--key",
        "name",
    ];
    assert_eq!(
        changes.check("jobs", &answer).map(|hit| hit.stdin),
        Some(true)
    );
    assert!(
        changes.check("jobs", &answer[..4]).is_none(),
        "--key is needed"
    );
    let twice = [
        "answer",
        "20261204-120000-backup-abcd",
        "--seq",
        "1",
        "--seq",
        "2",
        "--key",
        "name",
    ];
    assert!(
        changes.check("jobs", &twice).is_none(),
        "--seq does not repeat"
    );
    assert!(changes.check("jobs", &["stop"]).is_none());
    assert!(changes.check("nothing", &["x"]).is_none());
    let copy = [
        "copy",
        "--from",
        "share:media",
        "--to",
        "share:other",
        "--permanent",
    ];
    assert_eq!(
        changes.check("fm", &copy).map(|hit| hit.selection),
        Some(true)
    );
}

fn rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(|line| line.split(' ').map(str::to_string).collect())
        .collect()
}

#[test]
fn a_package_declares_reads_and_changes_of_its_own_rows() {
    let web: PackageWeb = serde_json::from_value(serde_json::json!({
        "reads": [{"words": "list", "kind": "tsv", "ttl": 30, "role": "viewer", "live": 30},
                  {"words": "show", "kind": "json", "ttl": 10, "args": ["^[a-z]{1,9}$"]}],
        "changes": [{"patterns": ["^add$", "^[a-z]+$"], "stdin": true, "role": "app-manager"},
                    {"fixed": ["^set$"], "opts": [{"flag": "--level", "pattern": "^[0-9]$"}], "stdin": true}],
        "page": {"title": "x"},
    }))
    .unwrap();
    let rows = rows("ext games list\next games show <x>\next games plan <x>\next games start <x>");
    let loaded = load("games", &web, &rows).unwrap();
    assert_eq!(loaded.reads.len(), 2);
    let first = loaded.reads.first().unwrap();
    assert_eq!(
        (first.read.words.join(" "), first.role, first.read.tier),
        ("ext games list".to_string(), Role::Viewer, Tier::Internal)
    );
    assert_eq!(loaded.reads.get(1).unwrap().role, Role::Admin);
    let (area, roles) = loaded.changes.unwrap();
    assert_eq!(area.name, "ext/games");
    assert_eq!(roles, [Role::AppManager, Role::Admin]);
    let mut changes = changes();
    changes.insert(area);
    assert_eq!(
        changes
            .check("ext/games", &["add", "x"])
            .map(|hit| hit.stdin),
        Some(false),
        "an exact shape takes no stdin"
    );
    assert_eq!(
        changes
            .check("ext/games", &["set", "--level", "3"])
            .map(|hit| hit.stdin),
        Some(true)
    );
    let mut reads = reads();
    for read in loaded.reads {
        reads.insert(read.read);
    }
    assert!(
        reads
            .resolve(&["ext", "games", "show", "abc"], &[])
            .is_some()
    );
    reads.remove_package("games");
    assert!(reads.resolve(&["ext", "games", "list"], &[]).is_none());
}

#[test]
fn a_wrong_package_entry_drops_the_package() {
    let rows = rows("ext games list\next games plan <x>");
    let cases = [
        serde_json::json!({"reads": [{"words": "other", "kind": "tsv", "ttl": 30}]}),
        serde_json::json!({"reads": [{"words": "list", "kind": "tsv", "ttl": 3601}]}),
        serde_json::json!({"reads": [{"words": "list", "kind": "tsv", "ttl": 30, "role": "owner"}]}),
        serde_json::json!({"changes": [{"patterns": ["^a$"]}]}),
        serde_json::json!({"reads": [{"words": "list", "kind": "tsv", "ttl": 30, "args": ["(?=a)"]}]}),
    ];
    for web in cases {
        let declared: PackageWeb = serde_json::from_value(web.clone()).unwrap();
        assert!(load("games", &declared, &rows).is_err(), "{web}");
    }
    assert!(load("Games", &PackageWeb::default(), &rows).is_err());
}

/// The probes of tests/web-allow-parity.sh: what scripts/web-serve.py answered for each request.
#[derive(Debug, Deserialize)]
struct Probes {
    reads: Vec<ReadProbe>,
    changes: Vec<ChangeProbe>,
}

/// Path segments, query pairs, the command line web-serve.py built (None: refused).
type ReadProbe = (Vec<String>, Vec<(String, String)>, Option<Vec<String>>);
/// Area, arguments, what the fitting shapes take on stdin: line, selection, document (None: refused).
type ChangeProbe = (String, Vec<String>, Option<(bool, bool, bool)>);

/// A few requests with the answers of scripts/web-serve.py, for a run without the probe file.
const BUILT_IN: &str = r#"{"reads": [[["ct", "list"], [], ["ct", "list"]], [["fm", "ls", "share:media"], [["path", "/a"]], ["fm", "ls", "share:media", "--path", "/a"]],
  [["disk", "ls", "data-1"], [["path", "shares/../x"]], null], [["jobs", "records"], [["n", "5"], ["state", "ok"]], ["jobs", "records", "5", "--state", "ok"]]],
  "changes": [["jobs", ["run", "hs-x.service"], [false, false, false]], ["ct", ["web", "bind", "add", "shares:media:/a/../b"], null]]}"#;

/// Set `HOBNIX_ALLOW_PROBES` to the file tests/web-allow-parity.sh writes; without it the requests of `BUILT_IN` are checked.
#[test]
fn the_answers_of_web_serve_py_are_the_same() {
    let text = std::env::var("HOBNIX_ALLOW_PROBES").map_or_else(
        |_| BUILT_IN.to_string(),
        |path| std::fs::read_to_string(path).unwrap(),
    );
    let probes: Probes = serde_json::from_str(&text).unwrap();
    let (reads, changes) = (reads(), changes());
    let mut differ = Vec::new();
    for (segments, query, want) in &probes.reads {
        let segments: Vec<&str> = segments.iter().map(String::as_str).collect();
        let query: Vec<(&str, &str)> = query
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let got = reads.resolve(&segments, &query).map(|(_, argv)| argv);
        if &got != want {
            differ.push(format!(
                "read {segments:?} {query:?}: rust {got:?}, python {want:?}"
            ));
        }
    }
    for (area, args, want) in &probes.changes {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let got = changes
            .check(area, &args)
            .map(|hit| (hit.stdin, hit.selection, hit.document));
        if &got != want {
            differ.push(format!(
                "change {area} {args:?}: rust {got:?}, python {want:?}"
            ));
        }
    }
    let checked = probes.reads.len() + probes.changes.len();
    differ.truncate(20);
    assert!(
        differ.is_empty(),
        "of {checked} requests these differ:\n{}",
        differ.join("\n")
    );
}

#[test]
fn the_core_topics_name_a_topic_for_each_read_that_has_one() {
    let topics = core_topics().unwrap();
    assert!(topics.len() > 80);
    let find = |words: &[&str]| {
        topics
            .iter()
            .find(|row| row.words == words)
            .map(|row| row.topic.clone())
    };
    assert_eq!(find(&["status"]), Some(Topic::Name("status".to_owned())));
    assert_eq!(
        find(&["pool", "info"]),
        Some(Topic::Pool("pool".to_owned(), "info".to_owned()))
    );
    assert_eq!(find(&["pool", "list"]), None);
    let reads = reads();
    let known: Vec<&[String]> = reads
        .entries()
        .iter()
        .map(|read| read.words.as_slice())
        .collect();
    assert!(
        topics
            .iter()
            .all(|row| known.contains(&row.words.as_slice()))
    );
}
