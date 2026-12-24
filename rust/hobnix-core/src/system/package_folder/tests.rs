use super::listing::{Entry, MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES, problem};
use super::tests_support::{GOOD, fixture, git, good_tree};
use super::*;

fn entry(path: &str, size: u64) -> Entry {
    Entry {
        mode: "100644".to_string(),
        id: "a".repeat(40),
        size,
        path: path.to_string(),
    }
}

#[test]
fn the_caps_hold_at_their_boundaries() {
    let at_most: Vec<Entry> = (0..MAX_FILES).map(|n| entry(&format!("f{n}"), 1)).collect();
    assert_eq!(problem(&at_most), None);
    let too_many: Vec<Entry> = (0..=MAX_FILES)
        .map(|n| entry(&format!("f{n}"), 1))
        .collect();
    assert!(problem(&too_many).is_some_and(|text| text.contains("more than")));
    assert_eq!(problem(&[entry("big", MAX_FILE_BYTES)]), None);
    assert!(
        problem(&[entry("big", MAX_FILE_BYTES + 1)]).is_some_and(|text| text.contains("larger"))
    );
    // 2 files of the largest size fill the total to its end; one byte more refuses
    let halves = MAX_TOTAL_BYTES / MAX_FILE_BYTES;
    let full: Vec<Entry> = (0..halves)
        .map(|n| entry(&format!("f{n}"), MAX_FILE_BYTES))
        .collect();
    assert_eq!(problem(&full), None);
    let mut over = full;
    over.push(entry("one-more", 1));
    assert!(problem(&over).is_some_and(|text| text.contains("together")));
    assert!(problem(&[entry("x", u64::MAX)]).is_some());
}

#[test]
fn a_name_or_mode_that_is_not_allowed_has_its_own_refusal() {
    let mut link = entry("a", 1);
    link.mode = "120000".to_string();
    assert!(problem(&[link]).is_some_and(|text| text.contains("only regular files")));
    let mut module = entry("m", 0);
    module.mode = "160000".to_string();
    assert!(problem(&[module]).is_some_and(|text| text.contains("mode 160000")));
    for path in ["../x", "a//b", ".git/config", "a/./b", "back\\slash"] {
        assert!(
            problem(&[entry(path, 1)]).is_some_and(|text| text.contains("not allowed")),
            "{path}"
        );
    }
    assert!(
        problem(&[entry("d/.gitattributes", 1)])
            .is_some_and(|text| text.contains(".gitattributes"))
    );
    assert!(
        problem(&[entry("a", 1), entry("A", 1)]).is_some_and(|text| text.contains("case only"))
    );
}

#[test]
fn the_listing_of_git_is_read_and_a_strange_one_is_refused() {
    let id = "b".repeat(40);
    let text = format!("100644 blob {id}      12\ta/b c\0100755 blob {id}       0\trun.sh\0");
    let entries = listing::parse(text.as_bytes()).expect("parse");
    assert_eq!(entries.len(), 2);
    assert_eq!((entries[0].path.as_str(), entries[0].size), ("a/b c", 12));
    assert!(entries[1].is_executable());
    assert!(listing::parse(b"no tab here\0").is_err());
    assert!(listing::parse(b"100644 blob\tx\0").is_err());
    assert!(listing::parse(b"100644 blob abc 1\t\xff\0").is_err());
}

#[test]
fn the_tree_hash_does_not_depend_on_the_order_and_sees_content_mode_and_name() {
    let file = |path, is_executable, content| hash::HashedFile {
        path,
        is_executable,
        content,
    };
    let first = hash::tree_hash(&[file("a", false, b"1"), file("b", true, b"2")]);
    assert_eq!(
        first,
        hash::tree_hash(&[file("b", true, b"2"), file("a", false, b"1")])
    );
    assert!(first.starts_with("sha256:") && first.len() == 71);
    assert_ne!(
        first,
        hash::tree_hash(&[file("a", false, b"1"), file("b", false, b"2")])
    );
    assert_ne!(
        first,
        hash::tree_hash(&[file("a", false, b"1"), file("c", true, b"2")])
    );
    assert_ne!(
        first,
        hash::tree_hash(&[file("a", false, b"1"), file("b", true, b"3")])
    );
}

fn text(verdict: Verdict<Vec<u8>>) -> String {
    match verdict {
        Verdict::Accepted(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Verdict::Refused(reason) => format!("REFUSED {reason}"),
    }
}

#[test]
fn a_folder_that_matches_its_tree_hash_is_read_and_kept_for_the_next_read() {
    let Some(fixture) = fixture("good", GOOD, false) else {
        return;
    };
    let tree = good_tree();
    let pin = fixture.pin(&tree);
    let read = |file: &str| text(fixture.folders.read(&pin, file, None).expect("read"));
    assert_eq!(read("sub/note.txt"), "hello");
    let cached = fixture.cached(&tree);
    assert_eq!(
        fs::read_to_string(cached.join("tree")).expect("marker"),
        format!("{tree}\n")
    );
    let mode = |path: &str| {
        fs::metadata(cached.join("pkg").join(path))
            .expect("meta")
            .permissions()
    };
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode("package.toml")) & 0o777,
        0o444
    );
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode("run.sh")) & 0o777,
        0o555
    );
    // the next read comes from the kept folder: it needs no clone
    fs::remove_dir_all(fixture.root.join("state/packages/repos")).expect("remove");
    assert_eq!(read("package.toml"), "name = \"x\"\n");
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn files_that_do_not_match_the_tree_hash_are_refused_and_nothing_is_kept() {
    let Some(fixture) = fixture("tampered", GOOD, false) else {
        return;
    };
    let tree = format!("sha256:{}", "0".repeat(64));
    let answer = text(
        fixture
            .folders
            .read(&fixture.pin(&tree), "package.toml", None)
            .expect("read"),
    );
    assert!(
        answer.contains("do not match the tree hash in the signed index"),
        "{answer}"
    );
    assert!(!fixture.cached(&tree).exists());
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_link_is_refused_with_its_own_words_and_a_missing_commit_is_not_fetched() {
    let Some(fixture) = fixture("link", GOOD, true) else {
        return;
    };
    let tree = good_tree();
    let answer = text(
        fixture
            .folders
            .read(&fixture.pin(&tree), "package.toml", None)
            .expect("read"),
    );
    assert!(
        answer.contains("only regular files are allowed") && !answer.contains("tree hash"),
        "{answer}"
    );
    let mut missing = fixture.pin(&tree);
    missing.commit = "c".repeat(40);
    let absent = text(
        fixture
            .folders
            .read(&missing, "package.toml", None)
            .expect("read"),
    );
    assert!(
        absent.contains("is not in the local clone yet (hs pkg fetch)"),
        "{absent}"
    );
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_name_that_leaves_the_folder_or_a_file_that_is_too_large_is_refused() {
    let Some(fixture) = fixture("names", GOOD, false) else {
        return;
    };
    let tree = good_tree();
    let pin = fixture.pin(&tree);
    for file in ["../x", "/etc/passwd", "a\\b", "C:x", "", "sub/../../x"] {
        let answer = text(fixture.folders.read(&pin, file, None).expect("read"));
        assert!(
            answer.contains("outside the package folder"),
            "{file}: {answer}"
        );
    }
    assert!(
        text(fixture.folders.read(&pin, "nothing", None).expect("read"))
            .contains("is not in the package")
    );
    assert!(
        text(
            fixture
                .folders
                .read(&pin, "sub/note.txt", Some(4))
                .expect("read")
        )
        .contains("larger than 4 bytes")
    );
    assert_eq!(
        text(
            fixture
                .folders
                .read(&pin, "sub/note.txt", Some(5))
                .expect("read")
        ),
        "hello"
    );
    let mut odd = fixture.pin(&tree);
    odd.path = "../other".to_string();
    assert!(
        text(
            fixture
                .folders
                .read(&odd, "package.toml", None)
                .expect("read")
        )
        .contains("in index.toml is not allowed")
    );
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_kept_folder_with_a_wrong_marker_or_without_its_files_is_built_again() {
    let Some(fixture) = fixture("repair", GOOD, false) else {
        return;
    };
    let tree = good_tree();
    let pin = fixture.pin(&tree);
    let read = || {
        text(
            fixture
                .folders
                .read(&pin, "package.toml", None)
                .expect("read"),
        )
    };
    assert_eq!(read(), "name = \"x\"\n");
    let cached = fixture.cached(&tree);
    fs::write(cached.join("tree"), "sha256:other\n").expect("marker");
    assert_eq!(read(), "name = \"x\"\n");
    assert_eq!(
        fs::read_to_string(cached.join("tree")).expect("marker"),
        format!("{tree}\n")
    );
    cache::remove_all(&cached.join("pkg"));
    assert_eq!(read(), "name = \"x\"\n");
    assert!(cached.join("pkg/package.toml").is_file());
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_state_folder_that_cannot_be_written_gives_the_same_answer_and_leaves_nothing() {
    let Some(fixture) = fixture("readonly", GOOD, false) else {
        return;
    };
    let tree = good_tree();
    // the place of the cache is a file: no folder can be made there
    fs::write(
        fixture.root.join("state/packages/index-cache"),
        "in the way",
    )
    .expect("block");
    let answer = text(
        fixture
            .folders
            .read(&fixture.pin(&tree), "sub/note.txt", None)
            .expect("read"),
    );
    assert_eq!(answer, "hello");
    assert!(fixture.root.join("state/packages/index-cache").is_file());
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_half_built_scratch_folder_of_a_killed_read_is_no_cache_and_does_not_get_in_the_way() {
    let Some(fixture) = fixture("killed", GOOD, false) else {
        return;
    };
    let tree = good_tree();
    let cached = fixture.cached(&tree);
    let leftover = cached.parent().expect("parent").join(".tmp-1-0-0");
    fs::create_dir_all(leftover.join("pkg/sub")).expect("scratch");
    fs::write(leftover.join("pkg/package.toml"), "half").expect("half");
    let read = fixture
        .folders
        .read(&fixture.pin(&tree), "package.toml", None)
        .expect("read");
    assert_eq!(text(read), "name = \"x\"\n");
    assert!(cached.join("tree").is_file());
    assert!(!cached.join("pkg/sub").exists() || cached.join("pkg/sub/note.txt").is_file());
    let _gone = fs::remove_dir_all(&fixture.root);
}

#[test]
fn a_file_at_a_release_tag_is_read_with_its_size_checked_first() {
    let Some(fixture) = fixture("tagged", GOOD, false) else {
        return;
    };
    let clone = fixture.root.join("state/packages/repos/official");
    assert!(git(&clone, &["tag", "v1.0.0"]).is_some());
    let read = |file: &str, limit: Option<usize>| {
        text(
            fixture
                .folders
                .read_tagged("official", "v1.0.0", "recipes/x", file, limit)
                .expect("read"),
        )
    };
    assert_eq!(read("sub/note.txt", None), "hello");
    assert_eq!(read("sub/note.txt", Some(5)), "hello");
    assert!(read("sub/note.txt", Some(4)).contains("larger than 4 bytes"));
    assert!(read("nothing", None).contains("is not in the package"));
    assert!(read("../x", None).contains("outside the package folder"));
    let other = text(
        fixture
            .folders
            .read_tagged("official", "v9", "recipes/x", "package.toml", None)
            .expect("read"),
    );
    assert!(other.contains("is not in the package"), "{other}");
    let option = text(
        fixture
            .folders
            .read_tagged("official", "--all", "recipes/x", "package.toml", None)
            .expect("read"),
    );
    assert!(option.contains("not allowed"), "{option}");
    let _gone = fs::remove_dir_all(&fixture.root);
}
