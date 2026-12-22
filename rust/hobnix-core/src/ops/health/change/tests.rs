use super::*;
use crate::ops::{Change, JobContext, NoInput};
use crate::system::MitigationMarks;
use crate::system::fake::{FakeHealthState, FakeKernel, FakeScripts, FakeSystemd};

fn host(acks: Option<&str>, paused: Option<&str>) -> (Host, crate::system::fake::Changes) {
    let state = FakeHealthState {
        acknowledgements: acks.map(str::to_string),
        now: 1000,
        acks_is_writable: true,
        actor: "ann".to_string(),
        marks: MitigationMarks {
            bulk_pause: paused.map(str::to_string),
            ..MitigationMarks::default()
        },
        // the expiry of the one problem that is there
        detached: Vec::new(),
        ..FakeHealthState::default()
    };
    let changes = state.changes.clone();
    (
        Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(FakeScripts::default()),
        )
        .with_health_state(Box::new(state)),
        changes,
    )
}

#[test]
fn the_id_the_time_and_the_note_are_checked_as_the_script_does() {
    assert!(check_id("disk:sda:smart").is_ok());
    assert!(check_id("a b.c(d)-e_f:g").is_ok());
    for bad in ["", ":x", "a/b", "a\tb"] {
        assert!(check_id(bad).is_err(), "{bad:?}");
    }
    assert!(check_id(&"a".repeat(101)).is_ok());
    assert!(check_id(&"a".repeat(102)).is_err());
    for good in ["90m", "12h", "7d", "2w", "0d", "9999w"] {
        assert!(check_for(good).is_ok(), "{good}");
    }
    for bad in ["7", "d", "10000d", "7x", "-1d", "7 d", "7dd"] {
        assert!(check_for(bad).is_err(), "{bad}");
    }
    assert!(check_note(&"x".repeat(200)).is_ok());
    assert!(check_note(&"x".repeat(201)).is_err());
}

#[test]
fn a_pause_is_needed_to_resume() {
    let (idle, _) = host(None, None);
    let error = HealthResume::plan(&NoInput, &idle).expect_err("refused");
    assert_eq!(error.message(), "Nothing is paused.");
    let (paused, _) = host_with_pause();
    let plan = HealthResume::plan(&NoInput, &paused).expect("plan");
    assert_eq!(plan.facts.heading, "lift the pause of the bulk jobs");
    assert_eq!(plan.facts.command, "bash /scripts/health-ack.sh resume");
    assert_eq!(plan.steps.len(), 2);
}

fn host_with_pause() -> (Host, crate::system::fake::Changes) {
    host(None, Some("auto=1\nkeys=a,b\n"))
}

#[test]
fn resuming_acknowledges_the_causes_and_lifts_the_pause() {
    struct Quiet;
    impl JobContext for Quiet {
        fn step(&mut self, _text: &str, _cancel: Option<CancelClass>) -> Result<()> {
            Ok(())
        }

        fn safe_point(&mut self) -> Result<()> {
            Ok(())
        }

        fn credential(&mut self, _name: crate::ops::CredentialName) -> Result<crate::Secret> {
            Err(Error::failed("no password"))
        }
    }
    let (host, changes) = host_with_pause();
    HealthResume::apply(&NoInput, &mut Quiet, &host).expect("resumed");
    let calls = changes.calls();
    assert_eq!(calls[0], "acks_writable");
    assert!(
        calls.contains(&"append_ack a|1000|-|ann|-".to_string()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"append_ack b|1000|-|ann|-".to_string()),
        "{calls:?}"
    );
    assert_eq!(calls.last().map(String::as_str), Some("lift_pause"));
}
