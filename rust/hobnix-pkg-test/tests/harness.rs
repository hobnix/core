//! The harness against a program written with the macros: dispatch, recorded answers, events and a failing command.
use hobnix_pkg::testing::FakeCtx;
use hobnix_pkg::{Event, LogLevel};
use hobnix_pkg_command::{Args, Commands, Ctx, Failure, Success, command, commands};
use hobnix_pkg_test::CommandRun;
use serde_json::json;

#[derive(Args)]
struct KeyArgs {
    /// the integration to ask
    provider: String,
}

#[command(
    name = "key",
    reads,
    help = "Say whether a key exists",
    help_de = "Sagt, ob ein Schlüssel da ist"
)]
fn key(ctx: &dyn Ctx, args: KeyArgs) -> Result<Success, Failure> {
    let KeyArgs { provider } = args;
    let io = |error: std::io::Error| Failure::failed(error.to_string());
    ctx.log(LogLevel::Info, "looking").map_err(io)?;
    ctx.emit(&Event::new("pkg.demo.asked", "key").text(&provider))
        .map_err(io)?;
    match ctx.credential("media", &provider) {
        Some(_) => Ok(Success::data(json!({"has_key": true}))),
        None => Err(Failure::not_found("no key")),
    }
}

fn program() -> Commands {
    commands!(package = "demo", script = "@/bin/demo", key)
}

#[test]
fn answers_come_from_the_fake_and_lines_are_read_back() {
    let answers = FakeCtx::new().with_credential("media", "radarr", "SECRET");
    let report = CommandRun::new(&["key"])
        .argv(&["radarr"])
        .answers(answers)
        .run_commands(&program());
    assert!(report.ok(), "{:?}", report.lines());
    assert_eq!(report.code(), 0);
    assert_eq!(report.data(), Some(&json!({"has_key": true})));
    assert_eq!(report.logs().len(), 1);
    assert_eq!(report.events().len(), 1);
    assert_eq!(report.events()[0]["kind"], "pkg.demo.asked");
}

#[test]
fn a_failure_has_its_code_and_exit_status_one() {
    let report = CommandRun::new(&["key"])
        .argv(&["sonarr"])
        .run_commands(&program());
    assert!(!report.ok());
    assert_eq!(report.code(), 1);
    assert_eq!(report.error_code(), Some("not_found"));
}

#[test]
fn an_unknown_command_is_not_found() {
    let report = CommandRun::new(&["nope"]).run_commands(&program());
    assert_eq!(report.error_code(), Some("not_found"));
}

#[test]
fn the_secret_never_reaches_the_lines() {
    let answers = FakeCtx::new().with_credential("media", "radarr", "SECRET");
    let report = CommandRun::new(&["key"])
        .argv(&["radarr"])
        .answers(answers)
        .run_commands(&program());
    assert!(!format!("{:?}", report.lines()).contains("SECRET"));
}
