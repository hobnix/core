use super::*;
use crate::ops::{FrontEnd, Requester};
use crate::system::fake::{FakeKernel, FakePackages, FakeParts, FakeScripts, FakeSystemd};
use crate::system::{Host, PackageFile, ProgramAnswer};
use serde_json::{Value, json};
use std::sync::Mutex;

const MANIFEST: &str = r#"
name = "game"
version = "1.0.0"
[[operation]]
name = "game world restore"
summary = "Restore the world"
kind = "change"
role = "app-manager"
callers = ["web"]
run = "restore.sh"
danger = "normal"
cancel = "now"
time_rule = { limit = 600 }
after_interrupt = { inspect_first = "Look at the world" }
targets = ["instance:{ct}"]
[[operation.input]]
name = "ct"
type = "name"
help = "The instance"
required = true
[operation.plan]
run = "plan.sh"
confirm = "input.ct"
"#;

fn host(answers: Vec<ProgramAnswer>) -> Host {
    let manifest = PackageFile {
        path: "/state/current/game/package.toml".to_string(),
        text: MANIFEST.to_string(),
        commands: None,
    };
    let scripts = FakeScripts {
        programs: Mutex::new(answers),
        ..FakeScripts::default()
    };
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
    .with_packages(Box::new(FakePackages {
        manifests: vec![manifest],
        installed: Some("[package.game]\n".to_string()),
        ..FakePackages::default()
    }))
    .with_parts(Box::new(FakeParts::default()))
}

fn answer(data: Value) -> ProgramAnswer {
    ProgramAnswer {
        code: "ok".to_string(),
        message: String::new(),
        data,
    }
}

fn plan_data() -> Value {
    json!({"steps": ["Stop", "Copy"], "confirm": "web", "facts": {"bytes": 1}})
}

fn person() -> Requester {
    Requester::person("ada", Role::AppManager, FrontEnd::Web)
}

fn operation(host: &Host) -> Packaged {
    find(host, "game world restore")
        .expect("read")
        .expect("declared")
}

#[test]
fn a_plan_has_the_programs_steps_and_the_inputs_name_to_type() {
    let host = host(vec![answer(plan_data())]);
    let plan = operation(&host)
        .plan(&person(), &json!({"ct": "web"}), &host)
        .expect("plan");
    assert_eq!(plan.confirm.as_deref(), Some("web"));
    assert_eq!(plan.steps, ["Stop", "Copy"]);
}

#[test]
fn a_change_of_an_instance_is_destructive_whatever_the_manifest_says() {
    let host = host(Vec::new());
    assert!(operation(&host).is_destructive());
}

#[test]
fn a_program_cannot_choose_what_is_typed() {
    let data = json!({"steps": [], "confirm": "other", "facts": {}});
    let host = host(vec![answer(data)]);
    let refused = operation(&host).plan(&person(), &json!({"ct": "web"}), &host);
    assert!(refused.is_err());
}

#[test]
fn a_bad_input_never_reaches_the_program() {
    let host = host(Vec::new());
    for input in [
        json!({}),
        json!({"ct": "../etc"}),
        json!({"ct": "web", "more": 1}),
        json!({"ct": 1}),
        json!("web"),
    ] {
        let refused = operation(&host).plan(&person(), &input, &host);
        assert!(
            matches!(refused, Err(Error::Refused(_))),
            "{input}: {refused:?}"
        );
    }
}

#[test]
fn a_viewer_and_the_command_line_are_refused() {
    let host = host(Vec::new());
    for requester in [
        Requester::person("vic", Role::Viewer, FrontEnd::Web),
        Requester::person("ada", Role::Admin, FrontEnd::Cli),
        Requester::package("game", "game.timer"),
    ] {
        let refused = operation(&host).plan(&requester, &json!({"ct": "web"}), &host);
        assert!(refused.is_err(), "{requester:?}");
    }
}
