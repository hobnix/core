use super::*;
use std::process::Command;

fn temp(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("hobnix-git-{tag}-{}", std::process::id()));
    if path.exists() {
        fs::remove_dir_all(&path).expect("an old folder is removed");
    }
    fs::create_dir_all(&path).expect("a folder");
    path
}

fn git(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(arguments)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("git runs");
    assert!(
        status.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

fn tool_for(folder: &Path) -> GitTool {
    GitTool::new(&Config::from_variables([
        ("HS_REPO", folder.as_os_str()),
        (
            "PATH",
            OsStr::new(&std::env::var("PATH").unwrap_or_default()),
        ),
    ]))
}

/// A checkout on `main` with an upstream that has two commits more, not fetched yet.
fn behind_checkout(tag: &str) -> PathBuf {
    let root = temp(tag);
    let (origin, repo, other) = (
        root.join("origin.git"),
        root.join("repo"),
        root.join("other"),
    );
    git(&root, &["init", "-q", "--bare", "origin.git"]);
    git(&root, &["clone", "-q", "origin.git", "repo"]);
    git(&repo, &["checkout", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(
        &root,
        &[
            "clone",
            "-q",
            "-b",
            "main",
            origin.to_str().expect("a path"),
            "other",
        ],
    );
    git(&other, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "three"]);
    git(&other, &["push", "-q", "origin", "main"]);
    repo
}

#[test]
fn a_checkout_reports_its_upstream_the_commits_behind_and_ahead_and_the_fetch_time_without_fetching()
 {
    let repo = behind_checkout("behind");
    let tool = tool_for(&repo);
    assert!(tool.has_checkout());
    let upstream = tool.upstream().expect("answer").expect("an upstream");
    assert_eq!(upstream.as_str(), "origin/main");
    assert_eq!(tool.commits_behind(&upstream).expect("answer"), Some(0));
    assert_eq!(tool.fetched_at().expect("answer"), None);
    git(&repo, &["fetch", "-q"]);
    assert_eq!(tool.commits_behind(&upstream).expect("answer"), Some(2));
    assert_eq!(tool.commits_ahead(&upstream).expect("answer"), Some(0));
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "local"]);
    assert_eq!(tool.commits_ahead(&upstream).expect("answer"), Some(1));
    assert!(
        tool.fetched_at()
            .expect("answer")
            .is_some_and(|seconds| seconds > 1_000_000_000)
    );
    // the reads fetched nothing
    let counted = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-list", "--count", "HEAD..origin/main"])
        .output()
        .expect("git runs");
    assert_eq!(String::from_utf8_lossy(&counted.stdout).trim(), "2");
}

#[test]
fn no_checkout_no_upstream_and_a_detached_head_have_nothing_to_report() {
    let folder = temp("none");
    let tool = tool_for(&folder);
    assert!(!tool.has_checkout());
    assert_eq!(tool.upstream().expect("answer"), None);
    git(&folder, &["init", "-q"]);
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    assert!(tool.has_checkout());
    assert_eq!(tool.upstream().expect("answer"), None);
    assert_eq!(tool.fetched_at().expect("answer"), None);
    let revision = Revision::parse("origin/main").expect("a name");
    assert_eq!(tool.commits_behind(&revision).expect("answer"), None);
}

#[test]
fn a_program_that_is_not_there_is_not_found() {
    let tool = GitTool::new(&Config::from_variables([
        ("HS_REPO", OsStr::new("/nonexistent")),
        ("PATH", OsStr::new("/nonexistent")),
    ]));
    let error = tool.upstream().expect_err("no git");
    assert!(matches!(error.kind(), SystemErrorKind::NotFound));
}

#[test]
fn a_name_that_could_be_an_option_or_more_than_a_name_is_not_a_revision() {
    for bad in [
        "",
        "-x",
        "--output=/etc/x",
        "a..b",
        "a b",
        "a\tb",
        "a~1",
        "a^",
        "a:b",
        "a?b",
        "a*b",
        "a[b",
        "a\\b",
        "@{u}",
        "a@{1}",
        "@",
        "a\nb",
    ] {
        assert!(Revision::parse(bad).is_none(), "{bad:?}");
    }
    for good in [
        "origin/main",
        "v1.2.3",
        "origin/feature-1",
        "0123abc",
        "refs/tags/v1.0.0-beta.1",
        "user@fix",
        "a{b}",
        "@x",
    ] {
        assert_eq!(Revision::parse(good).expect(good).as_str(), good);
    }
}

#[test]
fn git_runs_as_the_owner_only_when_this_process_is_root_and_the_owner_is_not() {
    let passwd =
        "root:x:0:0:root:/root:/bin/bash\nhs:x:1000:100:Hs:/home/hs:/bin/bash\nodd:x:1001:::\n";
    assert_eq!(identity(1000, 1000, 5, passwd), None);
    assert_eq!(identity(0, 0, 0, passwd), None);
    // (owner, group of the folder) and what the table of users gives: user, group, home
    let owners = [
        ((1000, 5), (1000, 100, "/home/hs")),
        // an owner that the table does not have: the group of the folder and no home
        ((4242, 77), (4242, 77, NO_HOME)),
        // a line of the table without a group or a home
        ((1001, 9), (1001, 9, NO_HOME)),
    ];
    for ((owner, folder_group), (uid, gid, home)) in owners {
        let found = identity(0, owner, folder_group, passwd).expect("the owner");
        assert_eq!(found, (RunAs { uid, gid }, home.to_string()), "{owner}");
    }
}

#[test]
fn the_effective_user_is_the_second_number_of_the_uid_line() {
    assert_eq!(
        effective_user("Name:\tx\nUid:\t1000\t0\t0\t0\nGid:\t0\t0\t0\t0\n"),
        Some(0)
    );
    assert_eq!(effective_user("Uid:\t5\t6\t7\t8\n"), Some(6));
    assert_eq!(effective_user("Name:\tx\n"), None);
    assert_eq!(effective_user("Uid:\t5\n"), None);
}
