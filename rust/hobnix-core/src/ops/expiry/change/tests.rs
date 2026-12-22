use super::*;
use crate::system::fake::{FakeExpiry, FakeKernel, FakeScripts, FakeSystemd};
use serde_json::json;

fn host(text: Option<&str>) -> (Host, crate::system::fake::Changes) {
    let expiry = FakeExpiry {
        text: text.map(str::to_string),
        today: Some("2026-10-11".to_string()),
        ..FakeExpiry::default()
    };
    let changes = expiry.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_expiry(Box::new(expiry));
    (host, changes)
}

#[test]
fn the_name_the_date_and_the_hint_are_checked_as_the_script_does() {
    assert!(check_name("Domain controller (dc1).cert-2").is_ok());
    assert!(check_name("").is_err());
    assert!(check_name(" lead").is_err());
    assert!(check_name("a/b").is_err());
    assert!(check_name(&"a".repeat(61)).is_ok());
    assert!(check_name(&"a".repeat(62)).is_err());
    assert!(check_date("2026-02-28").is_ok());
    for bad in [
        "2026-02-30",
        "2026-13-01",
        "26-01-01",
        "2026-1-01",
        "tomorrow",
        "",
    ] {
        assert!(check_date(bad).is_err(), "{bad}");
    }
    assert!(check_renew(&"x".repeat(120)).is_ok());
    assert!(check_renew(&"x".repeat(121)).is_err());
    assert!(check_renew("a\tb").is_err());
    assert!(check_renew("a\nb").is_err());
}

#[test]
fn the_plan_of_an_add_names_the_steps_the_warning_and_the_command() {
    let (host, _) = host(Some("web\t2027-01-01\told\n"));
    let input = AddInput {
        name: "web".to_string(),
        date: "2027-06-01".to_string(),
        renew: "run the renewal".to_string(),
    };
    let plan = ExpiryAdd::plan(&input, &host).expect("plan");
    assert_eq!(
        plan.steps,
        [
            "write down that web runs out on 2027-06-01",
            "keep the hint: run the renewal"
        ]
    );
    assert_eq!(plan.facts.heading, "add web to the expiry dates");
    assert_eq!(
        plan.facts.warn,
        "web is on the list already: its date and hint are replaced."
    );
    assert_eq!(
        plan.facts.command,
        "bash /scripts/expiry.sh add web 2027-06-01 run the renewal"
    );
    let fresh = ExpiryAdd::plan(
        &AddInput {
            name: "new".to_string(),
            date: "2027-06-01".to_string(),
            renew: String::new(),
        },
        &host,
    )
    .expect("plan");
    assert_eq!(fresh.steps.len(), 1);
    assert_eq!(fresh.facts.warn, "");
    assert_eq!(
        fresh.facts.command,
        "bash /scripts/expiry.sh add new 2027-06-01"
    );
}

#[test]
fn removing_an_entry_that_is_not_there_is_refused_with_its_code() {
    let (host, _) = host(Some("web\t2027-01-01\told\n"));
    let error = ExpiryRemove::plan(
        &RemoveInput {
            name: "nope".to_string(),
        },
        &host,
    )
    .expect_err("refused");
    let cause =
        std::error::Error::source(&error).and_then(|cause| cause.downcast_ref::<ExpiryRefusal>());
    assert_eq!(cause.map(ExpiryRefusal::code), Some("expiry.unknown"));
    assert_eq!(error.message(), "There is no entry called 'nope'.");
    let plan = ExpiryRemove::plan(
        &RemoveInput {
            name: "web".to_string(),
        },
        &host,
    )
    .expect("plan");
    assert_eq!(plan.steps, ["take web off the list"]);
    assert_eq!(plan.facts.command, "bash /scripts/expiry.sh remove web");
}

#[test]
fn both_operations_are_inline_changes_without_a_lock() {
    for name in ["expiry add", "expiry remove"] {
        let operation = crate::ops::find(name).expect("registered");
        let input = if name == "expiry add" {
            json!({"name": "a", "date": "2027-01-01"})
        } else {
            json!({"name": "a"})
        };
        assert_eq!(operation.targets(&input).expect("targets"), Vec::new());
    }
}
