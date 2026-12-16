use super::*;
use crate::Error;
use crate::ops::{Access, Caller, NoInput, Resource, Role};
use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};

/// One English line per OP3 rule that `change` breaks.
pub(crate) fn problems(
    declaration: &Declaration,
    change: &ChangeDeclaration,
    credentials: &[CredentialName],
) -> Vec<String> {
    let name = declaration.name;
    let mut found = Vec::new();
    if declaration.role == Role::Viewer {
        found.push(format!("{name}: a change is never for viewers"));
    }
    let inspect_first = matches!(change.after_interrupt, AfterInterrupt::InspectFirst { .. });
    if change.danger == Danger::Destructive && !inspect_first {
        found.push(format!("{name}: a destructive change is inspect-first"));
    }
    if change.run == RunMode::Inline
        && (change.cancel != CancelClass::Never || change.push_on_success)
    {
        found.push(format!(
            "{name}: an inline change cannot be cancelled and sends no push"
        ));
    }
    let ensure = name.split(' ').next() == Some("ensure");
    if ensure && change.after_interrupt != AfterInterrupt::SafeToRepeat {
        found.push(format!("{name}: an ensure change is safe-to-repeat"));
    }
    if let AfterInterrupt::InspectFirst { how } = change.after_interrupt
        && (how.is_empty() || how.contains('\n'))
    {
        found.push(format!("{name}: inspect-first needs one line of how"));
    }
    let seconds = match change.time_rule {
        TimeRule::Limit { seconds } | TimeRule::LongestQuiet { seconds } => seconds,
    };
    if seconds == 0 {
        found.push(format!("{name}: the time rule needs seconds"));
    }
    for credential in credentials
        .iter()
        .filter(|credential| !credential.is_valid())
    {
        found.push(format!("{name}: bad credential name {credential}"));
    }
    found
}

/// A change that only the tests need: it writes one event.
struct ProbeChange;

impl Change for ProbeChange {
    type Input = NoInput;
    type Facts = bool;
    const DECLARATION: Declaration = Declaration {
        name: "test change",
        summary: "A change for tests",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Normal,
        cancel: CancelClass::AtSafePoint,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 60 },
        after_interrupt: AfterInterrupt::SafeToRepeat,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Instances,
            access: Access::Changes,
        }]
    }

    fn plan(_input: &NoInput, host: &Host) -> Result<Plan<bool>> {
        Ok(Plan {
            steps: vec!["Write a test event".to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: host.systemd().is_unit_active("hs-test"),
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("Write a test event", None)?;
        host.scripts()
            .emit_event("test.change", "-", "-", Some("info"), Some("{}"))
            .map_err(Error::from)?;
        job.safe_point()
    }
}

/// A job context that writes down what it was told.
#[derive(Debug, Default)]
struct RecordingContext {
    seen: Vec<String>,
}

impl JobContext for RecordingContext {
    fn step(&mut self, text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        self.seen.push(format!("step {text}"));
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        self.seen.push("safe point".to_string());
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        self.seen.push(format!("credential {name}"));
        Err(Error::refused("no password here"))
    }
}

fn host_with(systemd: FakeSystemd, scripts: FakeScripts) -> Host {
    Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
}

fn declaration(name: &'static str, role: Role) -> Declaration {
    Declaration {
        name,
        summary: "A change for tests",
        role,
        callers: &[Caller::Cli],
    }
}

const RIGHT: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Job,
    danger: Danger::Normal,
    cancel: CancelClass::Now,
    push_on_success: true,
    time_rule: TimeRule::LongestQuiet { seconds: 600 },
    after_interrupt: AfterInterrupt::InspectFirst {
        how: "Look at the pool.",
    },
};

#[test]
fn each_rule_names_what_is_wrong() {
    let admin = declaration("pool grow", Role::Admin);
    assert_eq!(problems(&admin, &RIGHT, &[]), Vec::<String>::new());
    let viewer = declaration("pool grow", Role::Viewer);
    assert_eq!(
        problems(&viewer, &RIGHT, &[]),
        ["pool grow: a change is never for viewers"]
    );
    let destructive = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Destructive,
        after_interrupt: AfterInterrupt::SafeToRepeat,
        ..RIGHT
    };
    assert_eq!(
        problems(&admin, &destructive, &[]),
        ["pool grow: a destructive change is inspect-first"]
    );
    for how in ["", "one\ntwo"] {
        let wrong = ChangeDeclaration {
            after_interrupt: AfterInterrupt::InspectFirst { how },
            ..RIGHT
        };
        assert_eq!(
            problems(&admin, &wrong, &[]),
            ["pool grow: inspect-first needs one line of how"]
        );
    }
    for time_rule in [
        TimeRule::Limit { seconds: 0 },
        TimeRule::LongestQuiet { seconds: 0 },
    ] {
        let wrong = ChangeDeclaration { time_rule, ..RIGHT };
        assert_eq!(
            problems(&admin, &wrong, &[]),
            ["pool grow: the time rule needs seconds"]
        );
    }
    let ensure = declaration("ensure instance running", Role::Admin);
    let repeat = ChangeDeclaration {
        after_interrupt: AfterInterrupt::SafeToRepeat,
        ..RIGHT
    };
    assert_eq!(problems(&ensure, &repeat, &[]), Vec::<String>::new());
    assert_eq!(
        problems(&ensure, &RIGHT, &[]),
        ["ensure instance running: an ensure change is safe-to-repeat"]
    );
}

#[test]
fn a_credential_name_is_short_lower_case_and_plain() {
    let admin = declaration("pool grow", Role::Admin);
    let good = [
        CredentialName("disk-passphrase"),
        CredentialName("a"),
        CredentialName("x9"),
    ];
    assert_eq!(problems(&admin, &RIGHT, &good), Vec::<String>::new());
    let long = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    assert_eq!(long.len(), 33);
    for bad in ["", "Disk", "a b", "../x", "a:b", "a_b", "a.b", long] {
        assert_eq!(
            problems(&admin, &RIGHT, &[CredentialName(bad)]),
            [format!("pool grow: bad credential name {bad}")]
        );
    }
}

#[test]
fn a_plan_changes_nothing() {
    for (active, expected) in [(vec!["hs-test"], true), (Vec::new(), false)] {
        let scripts = FakeScripts::default();
        let changes = scripts.changes.clone();
        let systemd = FakeSystemd {
            active,
            ..FakeSystemd::default()
        };
        let host = host_with(systemd, scripts);
        let plan = ProbeChange::plan(&NoInput, &host).expect("a plan");
        assert_eq!(plan.facts, expected);
        assert_eq!(plan.steps, ["Write a test event"]);
        assert_eq!(plan.confirm, None);
        assert_eq!(changes.calls(), Vec::<String>::new());
    }
}

#[test]
fn apply_reports_its_steps_and_makes_its_change() {
    let scripts = FakeScripts::default();
    let changes = scripts.changes.clone();
    let host = host_with(FakeSystemd::default(), scripts);
    let mut job = RecordingContext::default();
    ProbeChange::apply(&NoInput, &mut job, &host).expect("applied");
    assert_eq!(job.seen, ["step Write a test event", "safe point"]);
    assert_eq!(changes.calls(), ["emit_event test.change - - info {}"]);
}

#[test]
fn a_plan_survives_a_round_trip_as_json() {
    let plan = Plan {
        steps: vec!["Grow the pool".to_string()],
        notes: Vec::new(),
        confirm: Some("sdb".to_string()),
        facts: true,
    };
    let value = serde_json::to_value(&plan).expect("a value");
    let keys: Vec<&str> = value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["steps", "notes", "confirm", "facts"]);
    let back: Plan<bool> = serde_json::from_value(value).expect("a plan");
    assert_eq!(back, plan);
}

#[test]
fn a_plan_stored_without_notes_has_none() {
    let stored = serde_json::json!({"steps": [], "confirm": null, "facts": true});
    let plan: Plan<bool> = serde_json::from_value(stored).expect("a plan");
    assert_eq!(plan.notes, Vec::<String>::new());
    assert!(plan.facts);
}

#[test]
fn the_words_are_those_of_op3() {
    assert_eq!(Danger::Normal.word(), "normal");
    assert_eq!(Danger::Destructive.word(), "destructive");
    assert_eq!(CancelClass::Now.word(), "now");
    assert_eq!(CancelClass::AtSafePoint.word(), "at-safe-point");
    assert_eq!(CancelClass::Never.word(), "never");
    assert_eq!(AfterInterrupt::SafeToRepeat.word(), "safe-to-repeat");
    let inspect = AfterInterrupt::InspectFirst { how: "Look." };
    assert_eq!(inspect.word(), "inspect-first");
}

#[test]
fn the_probe_change_follows_op3() {
    let found = problems(
        &ProbeChange::DECLARATION,
        &ProbeChange::CHANGE,
        ProbeChange::CREDENTIALS,
    );
    assert_eq!(found, Vec::<String>::new());
    let targets = ProbeChange::targets(&NoInput);
    assert!(
        targets
            .iter()
            .all(|target| target.access == Access::Changes)
    );
}

#[test]
fn an_inline_change_cannot_be_cancelled_and_sends_no_push() {
    let admin = declaration("config set", Role::Admin);
    let quick = ChangeDeclaration {
        run: RunMode::Inline,
        cancel: CancelClass::Never,
        push_on_success: false,
        after_interrupt: AfterInterrupt::SafeToRepeat,
        ..RIGHT
    };
    assert_eq!(problems(&admin, &quick, &[]), Vec::<String>::new());
    for wrong in [
        ChangeDeclaration {
            cancel: CancelClass::Now,
            ..quick
        },
        ChangeDeclaration {
            push_on_success: true,
            ..quick
        },
    ] {
        assert_eq!(
            problems(&admin, &wrong, &[]),
            ["config set: an inline change cannot be cancelled and sends no push"]
        );
    }
    assert_eq!(RunMode::Inline.word(), "inline");
    assert_eq!(RunMode::Job.word(), "job");
}
