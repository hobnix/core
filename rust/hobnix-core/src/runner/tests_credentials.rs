//! The passwords of a core job (ADR 0038 JR16, JR17): exactly the declared ones are handed to the unit, never to the record or the
//! details, and `apply` reads them inside the unit.

use super::fake::{PASSWORD, PASSWORD_VALUE, PasswordChange, ScriptedChange};
use super::tests_start::origin;
use super::*;
use super::{fake_events::FakeEvents, fake_locker::FakeLocker};
use crate::Secret;
use crate::db::tests::TempDir;
use crate::jobs::Store;
use crate::jobs::test_support::TemporaryDirectory;
use crate::ops::Change;
use crate::ops::{CredentialName, NoInput};
use crate::system::Host;
use crate::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};

/// A store without a rate limit, so that every step is written.
fn store_of(temporary: &TemporaryDirectory) -> Store {
    let mut store = temporary.store();
    store.rate = 0.0;
    store
}

/// A host with the change calls of its systemd and of its scripts.
fn fake_host() -> (Host, Changes, Changes) {
    let systemd = FakeSystemd::default();
    let units = systemd.changes.clone();
    let scripts = FakeScripts::default();
    let script_calls = scripts.changes.clone();
    let host = Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    (host, units, script_calls)
}

/// Starts `C` from the command line, with its locks free.
fn start_of<C: Change>(
    input: &C::Input,
    given: &[(CredentialName, &Secret)],
    host: &Host,
    book: StoreBook<'_>,
) -> Result<Started> {
    let by_cli = origin("cli", "");
    start_change::<C>(
        input,
        by_cli,
        given,
        host,
        &book,
        &FakeLocker::default(),
        &FakeEvents::default(),
    )
}

/// Starts the password change with `secret` as its password; returns the job id.
fn start_with(secret: &Secret, host: &Host, book: StoreBook<'_>) -> String {
    let given = [(PASSWORD, secret)];
    match start_of::<PasswordChange>(&NoInput, &given, host, book) {
        Ok(Started::New { job, problems }) if problems.is_empty() => job,
        other => panic!("a new job was expected: {other:?}"),
    }
}

/// The files of the store; none when its folder was never made.
fn record_files(store: &Store) -> Vec<std::path::PathBuf> {
    store
        .dir
        .read_dir()
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect()
}

#[test]
fn start_refuses_a_missing_or_extra_password() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, units, _) = fake_host();
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let missing = start_of::<PasswordChange>(&NoInput, &[], &host, book).expect_err("no password");
    assert!(matches!(missing, Error::Refused(_)), "{missing:?}");
    assert_eq!(
        missing.message(),
        "test password change needs the password pw"
    );
    let secret = Secret::new(PASSWORD_VALUE);
    let other = [(PASSWORD, &secret), (CredentialName("other"), &secret)];
    let extra =
        start_of::<PasswordChange>(&NoInput, &other, &host, book).expect_err("one too many");
    assert_eq!(
        extra.message(),
        "test password change takes no password other"
    );
    let given = [(PASSWORD, &secret)];
    let none =
        start_of::<ScriptedChange>(&Vec::new(), &given, &host, book).expect_err("takes none");
    assert_eq!(none.message(), "test scripted change takes no password pw");
    assert!(units.calls().is_empty());
    assert!(record_files(&store).is_empty());
}

#[test]
fn start_refuses_a_password_given_twice() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, units, _) = fake_host();
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let secret = Secret::new(PASSWORD_VALUE);
    let twice = [(PASSWORD, &secret), (PASSWORD, &secret)];
    let error = start_of::<PasswordChange>(&NoInput, &twice, &host, book).expect_err("twice");
    assert!(matches!(error, Error::Refused(_)), "{error:?}");
    assert_eq!(
        error.message(),
        "test password change takes the password pw once"
    );
    assert!(units.calls().is_empty());
    assert!(record_files(&store).is_empty());
}

#[test]
fn details_never_hold_the_password() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, units, _) = fake_host();
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let secret = Secret::new(PASSWORD_VALUE);
    let job = start_with(&secret, &host, book);
    let unit = format!("hs-job-{job}");
    assert_eq!(
        units.calls(),
        [format!(
            "start_job_unit {unit} job run {job} LoadCredential=pw:{unit}.pw"
        )]
    );
    let files = record_files(&store);
    assert!(
        files
            .iter()
            .any(|path| path.ends_with(format!("{job}.details")))
    );
    for path in files {
        let bytes = std::fs::read(&path).expect("a file");
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(PASSWORD_VALUE), "{}", path.display());
    }
}

#[test]
fn apply_gets_the_declared_password_and_no_other() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _, scripts) = fake_host();
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let secret = Secret::new(PASSWORD_VALUE);
    let job = start_with(&secret, &host, book);
    let folder = TempDir::new("runner-apply-password");
    std::fs::write(folder.0.join("pw"), PASSWORD_VALUE).expect("written");
    let free = FakeLocker::default();
    let ended = run_job(&job, book, &host, Some(&folder.0), &free).expect("begun");
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert_eq!(
        scripts.calls(),
        [
            // the claim, the unit, the begin and the step each count the records up, and the end; each job event after its write
            "bump_job_records".to_string(),
            "bump_job_records".to_string(),
            "bump_job_records".to_string(),
            format!("emit_event job.running {job} job started - -"),
            "bump_job_records".to_string(),
            "emit_event other-refused - - info {}".to_string(),
            "emit_event password-right - - info {}".to_string(),
            "bump_job_records".to_string(),
            format!("emit_event job.ok {job} job finished - -"),
            "refresh_live instance:*".to_string(),
        ]
    );
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("ok"));
}

#[test]
fn a_lost_password_fails_the_job_and_changes_nothing() {
    // JR17: after a restart the copy of systemd is gone; nothing starts the job again
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _, scripts) = fake_host();
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let secret = Secret::new(PASSWORD_VALUE);
    let empty = TempDir::new("runner-lost-password");
    let text = "pw: the password is gone (the server restarted?); start it again";
    for folder in [Some(empty.0.as_path()), None] {
        let job = start_with(&secret, &host, book);
        let free = FakeLocker::default();
        let ended = run_job(&job, book, &host, folder, &free).expect("begun");
        let Outcome::Failed(error) = &ended.outcome else {
            panic!("{ended:?}");
        };
        assert_eq!(error.message(), text);
        let record = store.load(&job).expect("the record");
        assert_eq!(record.state.as_deref(), Some("failed"));
        assert!(record.step.is_none());
    }
    assert!(
        scripts
            .calls()
            .iter()
            // the job's own events are no change of apply
            .all(|call| !call.starts_with("emit_event") || call.starts_with("emit_event job."))
    );
}
