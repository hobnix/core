use super::*;
use crate::system::fake::{FakeKernel, FakeResticPrune, FakeScripts, FakeSystemd};
use crate::system::{ResticPrune, Retention, SystemError};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type Answer<T> = std::result::Result<T, SystemError>;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A repository folder with a `config` file and a password file; removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(with_config: bool) -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "hobnix-bverify-test-{}-{number}",
            std::process::id()
        ));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("repo")).unwrap();
        if with_config {
            fs::write(dir.join("repo/config"), b"x").unwrap();
        }
        fs::write(dir.join("pw"), b"secret").unwrap();
        Tmp(dir)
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
    fn unlock(&self, _: &Path, _: &Path, _: bool) -> Answer<()> {
        Ok(())
    }
    fn locks(&self, _: &Path, _: &Path) -> Answer<Vec<u8>> {
        Ok(Vec::new())
    }
    fn forget_and_prune(
        &self,
        _: &Path,
        _: &Path,
        _: Retention,
        _: &mut dyn FnMut(&str),
    ) -> Answer<()> {
        Ok(())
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

fn verify(tmp: &Tmp, fake: FakeResticPrune) -> (Result<()>, Vec<String>, Vec<String>) {
    let fake = Arc::new(fake);
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_restic_prune(Box::new(Shared(Arc::clone(&fake))));
    let mut text = Vec::new();
    let result = run(
        &host,
        &VerifyRequest {
            repository: &tmp.0.join("repo"),
            password_file: &tmp.0.join("pw"),
        },
        &mut |line| text.push(line.to_string()),
    );
    (result, text, fake.calls())
}

#[test]
fn a_good_check_reads_a_tenth_and_passes_the_text_on() {
    let tmp = Tmp::new(true);
    let fake = FakeResticPrune {
        check_lines: vec!["no errors were found".to_string()],
        ..FakeResticPrune::default()
    };
    let (result, text, calls) = verify(&tmp, fake);
    assert!(result.is_ok());
    assert_eq!(text, ["no errors were found"]);
    assert_eq!(calls, ["check subset 10%"]);
}

#[test]
fn a_failing_check_is_failed_not_refused() {
    let tmp = Tmp::new(true);
    let fake = FakeResticPrune {
        check_exit: Some(1),
        ..FakeResticPrune::default()
    };
    let (result, _, calls) = verify(&tmp, fake);
    assert!(matches!(result, Err(Error::Failed(_))));
    assert_eq!(calls, ["check subset 10%"]);
}

#[test]
fn no_repository_is_refused_before_restic() {
    let tmp = Tmp::new(false);
    let (result, _, calls) = verify(&tmp, FakeResticPrune::default());
    assert!(matches!(result, Err(Error::Refused(_))));
    assert!(calls.is_empty());
}

#[test]
fn no_password_file_is_refused_before_restic() {
    let tmp = Tmp::new(true);
    fs::remove_file(tmp.0.join("pw")).unwrap();
    let (result, _, calls) = verify(&tmp, FakeResticPrune::default());
    assert!(matches!(result, Err(Error::Refused(_))));
    assert!(calls.is_empty());
}
