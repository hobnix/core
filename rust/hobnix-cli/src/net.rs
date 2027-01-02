//! `hobnix net-nics --list`, `net-check --list`, `netmap-counters`, `dns raw` and `ports --list`: the network reads of `hs sys` (the scripts
//! of those names stay as the fallbacks of the rows).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, PlanTexts, Result};
use serde_json::{Map, Value};

const EXIT_NO_SERVICE: u8 = 3;

pub(crate) fn run(word: &str, args: &[String], config: &Config) -> Result<u8> {
    if word == "unifi" {
        return unifi(args, config);
    }
    if word == "services" {
        return services(args, config);
    }
    if word == "gateway" {
        return gateway(args, config);
    }
    if word == "netmap" {
        return netmap(args, config);
    }
    let listed = args.len() == 1 && args.first().is_some_and(|flag| flag == "--list");
    let name = match word {
        "net-nics" if listed => "net nics",
        "net-check" if listed => "net check",
        "netmap-counters" if args.is_empty() => "netmap counters",
        "dns" if args.len() == 1 && args.first().is_some_and(|given| given == "raw") => "dns list",
        "ports" if listed => "ports list",
        _ => {
            return Err(Error::refused(format!(
                "usage: hobnix {word}{}",
                usage_of(word)
            )));
        }
    };
    let answer = read(name, Map::new(), config)?;
    // `net check` and `ports list` print their rows and still say that one of them is bad
    let bad = match name {
        "net check" => Some((1, "fail")),
        "ports list" => Some((6, "WARN")),
        _ => None,
    };
    let failed = bad.is_some_and(|(column, marker)| {
        answer
            .lines()
            .any(|line| line.split('\t').nth(column) == Some(marker))
    });
    Ok(if failed { EXIT_REFUSED } else { EXIT_OK })
}

/// Make the read `name` with these input fields, print its lines and give them back.
fn read(name: &str, input: Map<String, Value>, config: &Config) -> Result<String> {
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let input = Value::Object(input);
    let lines = operation
        .call(&requester, &input, &Host::from_config(config))?
        .sys_lines()
        .to_string();
    output::answer(&lines)?;
    Ok(lines)
}

/// `hobnix unifi networks|clients|used <ip>|reserved <mac>`.
fn unifi(args: &[String], config: &Config) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (name, input) = match words.as_slice() {
        ["networks"] => ("unifi networks", None),
        ["clients"] => ("unifi clients", None),
        ["used", ip] => ("unifi used", Some(("ip", *ip))),
        ["reserved", mac] => ("unifi reserved", Some(("mac", *mac))),
        _ => {
            return Err(Error::refused(
                "usage: hobnix unifi networks|clients|used <ip>|reserved <mac>",
            ));
        }
    };
    let input = input
        .into_iter()
        .map(|(field, value)| (field.to_string(), Value::from(value)))
        .collect();
    read(name, input, config)?;
    Ok(EXIT_OK)
}

/// `hobnix gateway --status|--routes|--certs|--health`, the words of the script.
fn gateway(args: &[String], config: &Config) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let name = match words.as_slice() {
        ["--status"] => "gateway status",
        ["--routes"] => "gateway routes",
        ["--certs"] => "gateway certs",
        ["--health"] => "gateway health",
        _ => {
            return Err(Error::refused(
                "usage: hobnix gateway --status|--routes|--certs|--health",
            ));
        }
    };
    read(name, Map::new(), config)?;
    Ok(EXIT_OK)
}

/// `hobnix netmap [topology]`.
fn netmap(args: &[String], config: &Config) -> Result<u8> {
    let name = match args {
        [] => "netmap",
        [word] if word == "topology" => "netmap topology",
        _ => return Err(Error::refused("usage: hobnix netmap [topology]")),
    };
    read(name, Map::new(), config)?;
    Ok(EXIT_OK)
}

/// `hobnix services list --plain | show <name> | apps`, the words of the script.
fn services(args: &[String], config: &Config) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut input = Map::new();
    let name = match words.as_slice() {
        ["list", "--plain"] => "services list",
        ["apps"] => "services app",
        ["plan", "--plain"] => "services plan",
        ["plan", "--plain", "--proxy", slot @ ("public" | "local")] => {
            input.insert("local".to_string(), Value::from(*slot == "local"));
            "services plan"
        }
        ["tiles"] => "services tiles",
        ["stats"] => "services stats",
        ["plan", rest @ ..] => return plan(rest, config),
        ["show", service] => {
            input.insert("name".to_string(), Value::from(*service));
            "services show"
        }
        _ => {
            return Err(Error::refused(
                "usage: hobnix services list --plain|show <name>|apps|plan --plain [--proxy public|local]|tiles|stats",
            ));
        }
    };
    match read(name, input, config) {
        Ok(_) => Ok(EXIT_OK),
        // the script says 3 for a name that is no service, and the web interface knows that number
        Err(error) if name == "services show" && matches!(error, Error::Missing(_)) => {
            let said = output::error_line(error.message());
            Ok(output::exit_with(said, EXIT_NO_SERVICE))
        }
        Err(error) => Err(error),
    }
}

/// `hobnix services plan --info F --routes F --addrs F [--owned F] [--specs F] [--explicit F] [--slot public|local]`, the words of
/// `services.py plan`: the planner on given reports (tests/services-plan.sh). The read of `hs sys` that asks the proxy comes with it.
fn plan(args: &[&str], config: &Config) -> Result<u8> {
    let usage = || {
        Error::refused(
            "usage: hobnix services plan --info <file> --routes <file> --addrs <file> [--owned|--specs|--explicit <file>] [--slot public|local]",
        )
    };
    let mut texts = PlanTexts::default();
    let mut given = Vec::new();
    for pair in args.chunks(2) {
        let [flag, value] = pair else {
            return Err(usage());
        };
        if *flag == "--slot" {
            texts.is_local = match *value {
                "public" => false,
                "local" => true,
                _ => return Err(usage()),
            };
            continue;
        }
        let text = std::fs::read_to_string(value)
            .map_err(|error| Error::failed(format!("cannot read {value}: {error}")))?;
        match *flag {
            "--info" => texts.info = text,
            "--routes" => texts.routes = text,
            "--addrs" => texts.addresses = text,
            "--owned" => texts.owned = text,
            "--specs" => texts.specs = Some(text),
            "--explicit" => texts.explicit = text,
            _ => return Err(usage()),
        }
        given.push(*flag);
    }
    if !["--info", "--routes", "--addrs"]
        .iter()
        .all(|needed| given.contains(needed))
    {
        return Err(usage());
    }
    output::answer(&hobnix_core::plan_lines(&Host::from_config(config), &texts))?;
    Ok(EXIT_OK)
}

fn usage_of(word: &str) -> &'static str {
    match word {
        "netmap-counters" => "",
        "dns" => " raw",
        _ => " --list",
    }
}
