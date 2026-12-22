use super::*;
use crate::system::fake::{FakeKernel, FakeResticRestorer, FakeScripts, FakeSystemd};
use crate::system::{ResticRestorer, RestoreCall, SystemError};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A folder with a target, a repository, a state folder and the folders of the extension services.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "hobnix-brestore-test-{}-{number}",
            std::process::id()
        ));
        let _removed = fs::remove_dir_all(&dir);
        for folder in ["to", "repo", "state", "pub", "priv/hs-ext", "other"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("repo/config"), b"x").unwrap();
        fs::write(dir.join("pw"), b"secret").unwrap();
        Tmp(dir)
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    fn verdict(&self, target: &Path, path: &str) -> std::result::Result<(), Refusal> {
        check(&RestoreCheck {
            snapshot: "latest",
            tag: "shares",
            target,
            path,
            state_dir: &self.at("state"),
            ext_pub: &self.at("pub"),
            ext_priv: &self.at("priv/hs-ext"),
        })
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn overlap(place: impl AsRef<Path>) -> std::result::Result<(), Refusal> {
    Err(Refusal::StateOverlap(
        place.as_ref().to_string_lossy().into_owned(),
    ))
}

#[test]
fn the_shapes_of_snapshot_and_tag() {
    for good in ["latest", "0123abcd", &"f".repeat(64)] {
        assert!(guard::snapshot_ok(good), "{good}");
    }
    for bad in [
        "",
        "latest ",
        "LATEST",
        "0123abc",
        &"f".repeat(65),
        "abcdefgg",
        "abcd1234:/x",
        "abcd1234\n",
    ] {
        assert!(!guard::snapshot_ok(bad), "{bad:?}");
    }
    for good in [
        "shares",
        "host",
        "ct:web",
        "a",
        "A.b_c-d:e",
        &format!("a{}", "b".repeat(80)),
    ] {
        assert!(guard::tag_ok(good), "{good}");
    }
    for bad in [
        "",
        "-x",
        ":x",
        "a b",
        "a/b",
        &format!("a{}", "b".repeat(81)),
        "a\n",
        "é",
    ] {
        assert!(!guard::tag_ok(bad), "{bad:?}");
    }
}

#[test]
fn the_order_of_the_checks_is_snapshot_tag_target_path() {
    let tmp = Tmp::new();
    let target = tmp.at("to");
    let ask = |snapshot, tag, folder: &Path, path| {
        check(&RestoreCheck {
            snapshot,
            tag,
            target: folder,
            path,
            state_dir: &tmp.at("state"),
            ext_pub: &tmp.at("pub"),
            ext_priv: &tmp.at("priv/hs-ext"),
        })
    };
    let missing = tmp.at("nowhere");
    assert_eq!(ask("x", "-", &missing, "rel"), Err(Refusal::BadSnapshot));
    assert_eq!(ask("latest", "-", &missing, "rel"), Err(Refusal::BadTag));
    assert_eq!(ask("latest", "t", &missing, "rel"), Err(Refusal::NoTarget));
    assert_eq!(
        ask("latest", "t", &target, "rel"),
        Err(Refusal::NotFullPath)
    );
    assert_eq!(ask("latest", "t", &target, ""), Err(Refusal::NotFullPath));
    assert_eq!(
        ask("latest", "t", &target, "/a/*"),
        Err(Refusal::PatternOrDot)
    );
    assert_eq!(ask("latest", "t", &target, "/a/b"), Ok(()));
}

#[test]
fn patterns_and_dot_parts_are_refused_for_every_target() {
    let tmp = Tmp::new();
    for path in [
        "/a/*", "/a/?", "/a/[x]", "/a\\b", "/a/./b", "/a/../b", "/a//b", "/a/.", "/a/..", "//a",
        "/.", "/..",
    ] {
        assert_eq!(
            tmp.verdict(&tmp.at("to"), path),
            Err(Refusal::PatternOrDot),
            "{path}"
        );
    }
    for path in ["/", "/a", "/a/b.c", "/.hidden", "/a/..b", "/a/b.", "/a/.b/"] {
        assert_eq!(tmp.verdict(&tmp.at("to"), path), Ok(()), "{path}");
    }
}

#[test]
fn the_state_and_the_service_folders_are_refused_in_both_directions() {
    let tmp = Tmp::new();
    let root = Path::new("/");
    // in place (the target is /): the places of the services and the state itself, below them, and above them
    let state = tmp.at("state");
    for place in [tmp.at("pub"), tmp.at("priv/hs-ext"), tmp.at("priv")] {
        let place = place.to_string_lossy().into_owned();
        assert_eq!(
            tmp.verdict(root, &place),
            overlap(PathBuf::from(&place)),
            "{place}"
        );
        let below = format!("{place}/sub/file");
        assert_eq!(
            tmp.verdict(root, &below),
            overlap(PathBuf::from(&below)),
            "{below}"
        );
    }
    // the state itself and its parents are refused, a file below it is not (the same as the Bash guard)
    let state_place = state.to_string_lossy().into_owned();
    assert_eq!(tmp.verdict(root, &state_place), overlap(state.clone()));
    assert_eq!(
        tmp.verdict(root, &format!("{state_place}/sub/file")),
        Ok(())
    );
    let above = tmp.0.to_string_lossy().into_owned();
    assert_eq!(tmp.verdict(root, &above), overlap(tmp.0.clone()));
    assert_eq!(tmp.verdict(root, "/"), overlap(PathBuf::from("/")));
    // the state folder is refused when the place is a parent of it, not when it is below the state
    assert_eq!(
        tmp.verdict(root, &tmp.at("other/x").to_string_lossy()),
        Ok(())
    );
}

#[test]
fn links_are_resolved_like_realpath_missing_ok() {
    let tmp = Tmp::new();
    let root = Path::new("/");
    symlink(tmp.at("pub"), tmp.at("other/into-pub")).unwrap();
    symlink("../pub", tmp.at("other/relative")).unwrap();
    symlink(tmp.at("other"), tmp.at("to/back")).unwrap();
    symlink(tmp.at("pub"), tmp.at("to-link")).unwrap();
    // a link in the path leads into a service folder
    let through = tmp.at("other/into-pub/file");
    assert_eq!(
        tmp.verdict(root, &through.to_string_lossy()),
        overlap(tmp.at("pub/file"))
    );
    let relative = tmp.at("other/relative/x");
    assert_eq!(
        tmp.verdict(root, &relative.to_string_lossy()),
        overlap(tmp.at("pub/x"))
    );
    // a target that is a link to a service folder, and one that leads there through a path below another target
    assert_eq!(
        tmp.verdict(&tmp.at("to-link"), "/f"),
        overlap(tmp.at("pub/f"))
    );
    assert_eq!(
        tmp.verdict(&tmp.at("to"), "/back/into-pub"),
        overlap(tmp.at("pub"))
    );
    // a link that points at a missing place is followed too
    symlink(tmp.at("priv/hs-ext/new"), tmp.at("other/dangling")).unwrap();
    assert_eq!(
        tmp.verdict(root, &tmp.at("other/dangling/f").to_string_lossy()),
        overlap(tmp.at("priv/hs-ext/new/f"))
    );
    // a link that loops cannot be resolved and is refused (versions of `realpath -m` differ on it: a restore fails closed),
    // and a chain of many links is followed to its end
    symlink(tmp.at("other/loop"), tmp.at("other/loop")).unwrap();
    assert_eq!(
        tmp.verdict(root, &tmp.at("other/loop/f").to_string_lossy()),
        Err(Refusal::UnresolvedPlace)
    );
    symlink("b", tmp.at("other/a")).unwrap();
    symlink("a", tmp.at("other/b")).unwrap();
    assert_eq!(
        tmp.verdict(root, &tmp.at("other/a/f").to_string_lossy()),
        Err(Refusal::UnresolvedPlace)
    );
    for number in 1..60 {
        symlink(
            format!("c{}", number + 1),
            tmp.at(&format!("other/c{number}")),
        )
        .unwrap();
    }
    symlink(tmp.at("pub"), tmp.at("other/c60")).unwrap();
    assert_eq!(
        tmp.verdict(root, &tmp.at("other/c1/f").to_string_lossy()),
        overlap(tmp.at("pub/f"))
    );
}

#[test]
fn a_relative_target_is_resolved_against_the_working_folder() {
    let tmp = Tmp::new();
    let current = std::env::current_dir().unwrap();
    let relative = tmp.at("to");
    // the folder exists; a relative path leads to the same place as the absolute one when it climbs from here
    let up = Path::new(&"../".repeat(current.components().count()))
        .join(relative.strip_prefix("/").unwrap());
    assert_eq!(tmp.verdict(&up, "/a"), Ok(()));
    let into_pub = Path::new(&"../".repeat(current.components().count()))
        .join(tmp.at("pub").strip_prefix("/").unwrap());
    assert_eq!(tmp.verdict(&into_pub, "/a"), overlap(tmp.at("pub/a")));
}

#[test]
fn an_empty_or_missing_state_place_is_refused() {
    let tmp = Tmp::new();
    let target = tmp.at("to");
    let ask = |state_dir: &Path, ext_priv: &Path| {
        check(&RestoreCheck {
            snapshot: "latest",
            tag: "t",
            target: &target,
            path: "/a",
            state_dir,
            ext_pub: &tmp.at("pub"),
            ext_priv,
        })
    };
    assert_eq!(
        ask(Path::new(""), &tmp.at("priv/hs-ext")),
        Err(Refusal::UnresolvedState)
    );
    assert_eq!(
        ask(&tmp.at("state"), Path::new("")),
        overlap(tmp.at("to/a"))
    );
}

#[test]
fn the_verdict_lines() {
    assert_eq!(verdict_line(&Ok(())), "ok");
    assert_eq!(verdict_line(&Err(Refusal::BadTag)), "refused\tbad_tag\t-");
    assert_eq!(
        verdict_line(&Err(Refusal::StateOverlap("/x/y".to_string()))),
        "refused\tstate_overlap\t/x/y"
    );
}

#[test]
fn the_parent_of_a_service_folder_is_taken_as_written() {
    assert_eq!(guard::dirname_for_tests("/a/b"), PathBuf::from("/a"));
    assert_eq!(guard::dirname_for_tests("/a"), PathBuf::from("/"));
    assert_eq!(guard::dirname_for_tests("/"), PathBuf::from("/"));
    assert_eq!(guard::dirname_for_tests("a"), PathBuf::from("."));
    assert_eq!(guard::dirname_for_tests("a/b/"), PathBuf::from("a"));
}

/// Shares the fake with the host, so the test can read its calls.
#[derive(Debug)]
struct Shared(Arc<FakeResticRestorer>);

impl ResticRestorer for Shared {
    fn restore(
        &self,
        call: &RestoreCall<'_>,
        on_line: &mut dyn FnMut(&str),
    ) -> std::result::Result<(), SystemError> {
        self.0.restore(call, on_line)
    }
}

fn run(
    tmp: &Tmp,
    fake: FakeResticRestorer,
    snapshot: &str,
    path: &str,
) -> (Result<bool>, Vec<String>, Vec<String>) {
    let fake = Arc::new(fake);
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic_restorer(Box::new(Shared(Arc::clone(&fake))));
    let mut text = Vec::new();
    let result = apply(
        &host,
        &RestoreRequest {
            repository: &tmp.at("repo"),
            password_file: &tmp.at("pw"),
            snapshot,
            tag: "shares",
            target: &tmp.at("to"),
            path,
        },
        &mut |line| text.push(line.to_string()),
    );
    (result, text, fake.calls())
}

#[test]
fn apply_gives_restic_exactly_the_argv_and_says_whether_the_path_is_there() {
    let tmp = Tmp::new();
    let fake = FakeResticRestorer {
        lines: vec!["restoring".to_string()],
        ..FakeResticRestorer::default()
    };
    let (result, text, calls) = run(&tmp, fake, "latest", "/bulk/shares/a");
    assert!(matches!(result, Ok(false)));
    assert_eq!(text, ["restoring"]);
    assert_eq!(
        calls,
        [format!(
            "restore latest --tag shares --target {} --include /bulk/shares/a",
            tmp.at("to").display()
        )]
    );
    fs::create_dir_all(tmp.at("to/bulk/shares")).unwrap();
    fs::write(tmp.at("to/bulk/shares/a"), b"x").unwrap();
    let (found, _, _) = run(
        &tmp,
        FakeResticRestorer::default(),
        "latest",
        "/bulk/shares/a",
    );
    assert!(matches!(found, Ok(true)));
}

#[test]
fn a_failing_restic_is_failed_and_a_bad_request_never_reaches_restic() {
    let tmp = Tmp::new();
    let failing = FakeResticRestorer {
        failing: true,
        ..FakeResticRestorer::default()
    };
    let (failed, _, failed_calls) = run(&tmp, failing, "latest", "/a");
    assert!(matches!(failed, Err(Error::Failed { .. })), "{failed:?}");
    assert_eq!(failed_calls.len(), 1);
    for (snapshot, path) in [("nope", "/a"), ("latest", "a")] {
        let (refused, _, refused_calls) = run(&tmp, FakeResticRestorer::default(), snapshot, path);
        assert!(
            matches!(refused, Err(Error::Refused(_))),
            "{snapshot} {path}"
        );
        assert!(refused_calls.is_empty());
    }
    fs::remove_file(tmp.at("repo/config")).unwrap();
    let (no_repo, _, no_repo_calls) = run(&tmp, FakeResticRestorer::default(), "latest", "/a");
    assert!(matches!(no_repo, Err(Error::Refused(_))));
    assert!(no_repo_calls.is_empty());
}
