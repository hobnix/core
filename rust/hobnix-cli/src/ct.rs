//! `hobnix ct --list|--pools|--profiles|<ct> --snapshots`: calls the operation `instance list|pools|profiles|snapshots` and writes its `hs sys ct ...` lines. `hobnix ct plan|start ...`:
//! instance start and stop as core jobs (power.rs).

use crate::output;
use hobnix_core::ops::{self, FrontEnd, Requester, Role, Trigger};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};

pub(crate) mod power;

const USAGE: &str = "usage: hobnix ct --list|--pools|--profiles | hobnix ct <ct> --snapshots | hobnix ct plan|start <ct> start|stop [--autostart off|no]";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let requester = requester(|name| std::env::var(name).ok());
    let is_snapshots = matches!(args, [_, word] if word == "--snapshots");
    if !is_snapshots && matches!(args.first().map(String::as_str), Some("plan" | "start")) {
        return match power::parse(args) {
            Ok(request) => power::run(&request, &requester, config),
            Err(refusal) => {
                output::answer(&power::refused_words(&refusal))?;
                Ok(EXIT_REFUSED)
            }
        };
    }
    let (name, input) = match args {
        [word] if word == "--list" => ("instance list", Value::Object(Map::new())),
        [word] if word == "--pools" => ("instance pools", Value::Object(Map::new())),
        [word] if word == "--profiles" => ("instance profiles", Value::Object(Map::new())),
        [instance, word] if word == "--snapshots" => (
            "instance snapshots",
            Value::Object(Map::from_iter([(
                "instance".to_string(),
                Value::String(instance.clone()),
            )])),
        ),
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// Who asks, from what `variable` says about the environment. `HS_CALLER` is read as scripts/lib/job.sh reads it: `web` and
/// `ui` are the web interface, `timer` is a timer, everything else is a person at the command line. `hs` runs as root, so a
/// person is an administrator here; the web interface checks the role of its user itself (ADR 0012).
pub(crate) fn requester(variable: impl Fn(&str) -> Option<String>) -> Requester {
    let filled = |name: &str| variable(name).filter(|value| !value.is_empty());
    let front_end = match filled("HS_CALLER").as_deref() {
        Some("timer") => {
            let unit = filled("HS_UNIT").unwrap_or_else(|| "-".to_string());
            return Requester::system(Trigger::Timer, unit);
        }
        Some("web" | "ui") => FrontEnd::Web,
        _ => FrontEnd::Cli,
    };
    let login = filled("SUDO_USER")
        .or_else(|| filled("USER"))
        .unwrap_or_else(|| "root".to_string());
    Requester::person(login, Role::Admin, front_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked_by(environment: &[(&str, &str)]) -> Requester {
        requester(|name| {
            environment
                .iter()
                .find(|(set, _)| *set == name)
                .map(|(_, value)| (*value).to_string())
        })
    }

    fn admin(login: &str, front_end: FrontEnd) -> Requester {
        Requester::person(login, Role::Admin, front_end)
    }

    #[test]
    fn the_web_interface_calls_itself_web_or_ui() {
        for caller in ["web", "ui"] {
            let requester = asked_by(&[("HS_CALLER", caller), ("USER", "root")]);
            assert_eq!(requester, admin("root", FrontEnd::Web), "{caller}");
        }
    }

    #[test]
    fn a_timer_is_the_system() {
        assert_eq!(
            asked_by(&[("HS_CALLER", "timer"), ("SUDO_USER", "anna")]),
            Requester::system(Trigger::Timer, "-")
        );
        assert_eq!(
            asked_by(&[("HS_CALLER", "timer"), ("HS_UNIT", "nightly.service")]),
            Requester::system(Trigger::Timer, "nightly.service")
        );
    }

    #[test]
    fn every_other_caller_is_a_person_at_the_command_line() {
        for caller in ["", "cli", "job", "test", "ext"] {
            let requester = asked_by(&[("HS_CALLER", caller)]);
            assert_eq!(requester, admin("root", FrontEnd::Cli), "{caller}");
        }
    }

    #[test]
    fn the_login_is_the_one_before_sudo() {
        assert_eq!(
            asked_by(&[("SUDO_USER", "anna"), ("USER", "root")]),
            admin("anna", FrontEnd::Cli)
        );
        assert_eq!(
            asked_by(&[("SUDO_USER", ""), ("USER", "ben")]),
            admin("ben", FrontEnd::Cli)
        );
    }

    #[test]
    fn anything_but_the_one_word_list_is_refused() {
        let config = Config::from_env();
        for args in [&[][..], &["--list", "--plain"], &["list"]] {
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            let error = run(&args, &config).expect_err("refused");
            assert!(matches!(error, Error::Refused(_)), "{error:?}");
            assert_eq!(error.message(), USAGE);
        }
    }
}
