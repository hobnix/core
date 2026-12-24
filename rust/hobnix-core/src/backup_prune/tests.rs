use super::*;
use crate::system::ResticPrune;
use crate::system::SystemError;
use crate::system::fake::{FakeKernel, FakeResticPrune, FakeScripts, FakeSystemd};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type Answer<T> = std::result::Result<T, SystemError>;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("hobnix-bp-test-{}-{number}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("repo/data/0a")).unwrap();
        fs::write(dir.join("repo/config"), b"x").unwrap();
        fs::write(dir.join("pw"), b"secret").unwrap();
        Tmp(dir)
    }

    fn repo(&self) -> PathBuf {
        self.0.join("repo")
    }

    fn file(&self, relative: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"data").unwrap();
    }

    fn exists(&self, relative: &str) -> bool {
        fs::symlink_metadata(self.0.join(relative)).is_ok()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

/// Shares the fake with the host, so the test can read its calls.
#[derive(Debug)]
struct Shared(Arc<FakeResticPrune>);

impl ResticPrune for Shared {
    fn unlock(&self, repository: &Path, password_file: &Path, remove_all: bool) -> Answer<()> {
        self.0.unlock(repository, password_file, remove_all)
    }
    fn locks(&self, repository: &Path, password_file: &Path) -> Answer<Vec<u8>> {
        self.0.locks(repository, password_file)
    }
    fn forget_and_prune(
        &self,
        repository: &Path,
        password_file: &Path,
        keep: Retention,
        on_line: &mut dyn FnMut(&str),
    ) -> Answer<()> {
        self.0
            .forget_and_prune(repository, password_file, keep, on_line)
    }
    fn check_subset(
        &self,
        repository: &Path,
        password_file: &Path,
        percent: u32,
        on_line: &mut dyn FnMut(&str),
    ) -> Answer<()> {
        self.0
            .check_subset(repository, password_file, percent, on_line)
    }
}

struct Run {
    result: Result<()>,
    machine: Vec<String>,
    text: Vec<String>,
    calls: Vec<String>,
}

fn run(tmp: &Tmp, fake: FakeResticPrune, restic_running: bool) -> Run {
    let fake = Arc::new(fake);
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic_prune(Box::new(Shared(Arc::clone(&fake))));
    let (mut machine, mut text) = (Vec::new(), Vec::new());
    let repository = tmp.repo();
    let password_file = tmp.0.join("pw");
    let result = apply(
        &host,
        &PruneRequest {
            repository: &repository,
            password_file: &password_file,
            restic_running,
        },
        &mut |line| machine.push(line.to_string()),
        &mut |line| text.push(line.to_string()),
    );
    Run {
        result,
        machine,
        text,
        calls: fake.calls(),
    }
}

#[test]
fn only_regular_files_with_tmp_in_the_name_under_data_go() {
    let tmp = Tmp::new();
    for gone in [
        "repo/data/0a/ab-tmp-1",
        "repo/data/0a/x-tmp-",
        "repo/data/0b/deep/er/y-tmp-z",
    ] {
        tmp.file(gone);
    }
    for kept in [
        "repo/data/0a/abcdef",
        "repo/data/0a/tmp-1",
        "repo/data/0a/ab-tmp",
        "repo/data/0a/ab_tmp_1",
        "repo/config-tmp-1",
        "repo/index/i-tmp-1",
        "repo/snapshots/s-tmp-1",
        "outside/data/o-tmp-1",
    ] {
        tmp.file(kept);
    }
    // a folder named like a leftover stays, and what is in it is judged on its own
    tmp.file("repo/data/dir-tmp-1/keep");
    tmp.file("repo/data/dir-tmp-1/inner-tmp-2");
    // links: never followed, never deleted, whatever they point at
    tmp.file("outside/target-tmp-1");
    symlink(
        tmp.0.join("outside/target-tmp-1"),
        tmp.0.join("repo/data/0a/link-tmp-1"),
    )
    .unwrap();
    symlink(tmp.0.join("outside"), tmp.0.join("repo/data/linkdir")).unwrap();
    symlink("nowhere", tmp.0.join("repo/data/0a/dangling-tmp-1")).unwrap();

    let ran = run(&tmp, FakeResticPrune::default(), false);
    ran.result.unwrap();
    assert_eq!(ran.machine.first().unwrap(), "tmp_deleted\t4");
    assert_eq!(ran.machine.get(1).unwrap(), "tmp_failed\t0");
    for gone in [
        "repo/data/0a/ab-tmp-1",
        "repo/data/0a/x-tmp-",
        "repo/data/0b/deep/er/y-tmp-z",
        "repo/data/dir-tmp-1/inner-tmp-2",
    ] {
        assert!(!tmp.exists(gone), "{gone}");
    }
    for kept in [
        "repo/data/0a/abcdef",
        "repo/data/0a/tmp-1",
        "repo/data/0a/ab-tmp",
        "repo/data/0a/ab_tmp_1",
        "repo/config-tmp-1",
        "repo/index/i-tmp-1",
        "repo/snapshots/s-tmp-1",
        "outside/data/o-tmp-1",
        "outside/target-tmp-1",
        "repo/data/dir-tmp-1/keep",
        "repo/data/0a/link-tmp-1",
        "repo/data/linkdir",
        "repo/data/0a/dangling-tmp-1",
        "repo/config",
    ] {
        assert!(tmp.exists(kept), "{kept}");
    }
}

#[test]
fn the_plan_counts_what_apply_deletes_and_changes_nothing() {
    let tmp = Tmp::new();
    tmp.file("repo/data/0a/a-tmp-1");
    tmp.file("repo/data/0a/b");
    symlink("a-tmp-1", tmp.0.join("repo/data/0a/c-tmp-1")).unwrap();
    assert_eq!(plan_lines(&tmp.repo()).unwrap(), ["tmp_files\t1"]);
    assert!(tmp.exists("repo/data/0a/a-tmp-1"));
    // a data folder that is a link, or is not there, is not planned: backup.sh then runs its own code
    fs::remove_dir_all(tmp.0.join("repo/data")).unwrap();
    assert!(plan_lines(&tmp.repo()).is_err());
    symlink(tmp.0.join("elsewhere"), tmp.0.join("repo/data")).unwrap();
    fs::create_dir(tmp.0.join("elsewhere")).unwrap();
    tmp.file("elsewhere/z-tmp-1");
    assert!(plan_lines(&tmp.repo()).is_err());
    let ran = run(&tmp, FakeResticPrune::default(), false);
    assert!(matches!(ran.result, Err(Error::Refused(_))));
    assert!(tmp.exists("elsewhere/z-tmp-1"));
    assert!(ran.calls.is_empty());
}

#[test]
fn a_refusal_comes_before_any_change() {
    let tmp = Tmp::new();
    tmp.file("repo/data/0a/a-tmp-1");
    fs::remove_file(tmp.0.join("pw")).unwrap();
    let ran = run(&tmp, FakeResticPrune::default(), false);
    assert!(matches!(ran.result, Err(Error::Refused(_))));
    assert!(ran.machine.is_empty() && ran.calls.is_empty());
    assert!(tmp.exists("repo/data/0a/a-tmp-1"));
    fs::write(tmp.0.join("pw"), b"x").unwrap();
    fs::remove_file(tmp.0.join("repo/config")).unwrap();
    let again = run(&tmp, FakeResticPrune::default(), false);
    assert!(matches!(again.result, Err(Error::Refused(_))));
    assert!(tmp.exists("repo/data/0a/a-tmp-1"));
}

#[test]
fn locks_are_forced_only_when_there_are_some_and_no_restic_runs() {
    for (locks, running, forced) in [
        ("abc\n", false, true),
        ("abc\n", true, false),
        ("", false, false),
        ("\n", false, false),
    ] {
        let tmp = Tmp::new();
        let fake = FakeResticPrune {
            locks: locks.into(),
            ..FakeResticPrune::default()
        };
        let ran = run(&tmp, fake, running);
        ran.result.unwrap();
        let mut expected = vec!["unlock", "list locks"];
        if forced {
            expected.push("unlock --remove-all");
        }
        expected.push("forget keep 7/4/6");
        assert_eq!(ran.calls, expected, "{locks:?} {running}");
        let want = format!("unlock_all\t{}", if forced { "yes" } else { "no" });
        assert!(ran.machine.contains(&want));
    }
}

#[test]
fn failing_unlock_and_list_do_not_stop_the_prune() {
    let tmp = Tmp::new();
    let fake = FakeResticPrune {
        failing_unlock: true,
        failing_locks: true,
        ..FakeResticPrune::default()
    };
    let ran = run(&tmp, fake, false);
    ran.result.unwrap();
    assert_eq!(ran.calls.last().unwrap(), "forget keep 7/4/6");
    assert_eq!(ran.machine.last().unwrap(), "forget\tdone");
}

#[test]
fn the_text_of_restic_is_passed_on_and_a_failed_forget_is_failed_after_the_count() {
    let tmp = Tmp::new();
    tmp.file("repo/data/0a/a-tmp-1");
    let fake = FakeResticPrune {
        lines: vec!["one".into(), "two".into()],
        failing_forget: true,
        ..FakeResticPrune::default()
    };
    let ran = run(&tmp, fake, false);
    assert!(matches!(ran.result, Err(Error::Failed(_))));
    assert_eq!(ran.text, ["one", "two"]);
    assert_eq!(ran.machine.first().unwrap(), "tmp_deleted\t1");
    assert_eq!(ran.machine.last().unwrap(), "forget\tstart");
    assert!(!tmp.exists("repo/data/0a/a-tmp-1"));
}

#[test]
fn the_retention_is_7_4_6() {
    assert_eq!(
        (RETENTION.daily, RETENTION.weekly, RETENTION.monthly),
        (7, 4, 6)
    );
}
