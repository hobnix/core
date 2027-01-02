//! `hobnix net-nics --list`, `net-check --list`, `netmap-counters`, `dns raw` and `ports --list`: the network reads of `hs sys` (the scripts
//! of those names stay as the fallbacks of the rows).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};

pub(crate) fn run(word: &str, args: &[String], config: &Config) -> Result<u8> {
    if word == "unifi" {
        return unifi(args, config);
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

fn usage_of(word: &str) -> &'static str {
    match word {
        "netmap-counters" => "",
        "dns" => " raw",
        _ => " --list",
    }
}
