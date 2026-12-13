//! `hobnix front <words...>`: the front of the `hs` commands (#1428, step P5). It takes the plain path itself and hands every other
//! command to the shell dispatcher, so what is not ported behaves as before (ADR 0033 P-f).
//!
//! The plain path is a row of the core registry, found as `find_row` of scripts/lib/hs.sh finds it, that is a script run with the
//! arguments `build_args` makes: no `long`, `changes`, `legacy:` or `proto` flag, no `rust:` script, no package row (`ext ...`), no
//! refusal by `extra_guard`, and no question to a person at a terminal (`sys_guard`). Everything else, and every command word that
//! is not a row, goes to `bash lib/hs.sh <words>` unchanged, which prints the refusals and asks the questions. Neither path starts
//! a daemon: the front works with `hobnixd` stopped.

use crate::registry::{self, Row};
use crate::resolve;
use hobnix_core::log::{self, Level};
use hobnix_core::system::Config;
use hobnix_core::{Error, Result};
use std::io::IsTerminal;
use std::os::unix::process::CommandExt;
use std::process::Command;

/// The program name people type; the one place that names it (the rename to `hn` is its own milestone, #1381).
const PROGRAM: &str = "hs";

/// Flags that need what only the shell dispatcher does: the offer of a job, the audit line and the refresh after a change, the
/// notice of a moved command, the command protocol of a package.
fn needs_shell(row: &Row) -> bool {
    row.script.starts_with("rust:")
        || row
            .flags
            .split(',')
            .any(|flag| matches!(flag, "long" | "changes" | "proto") || flag.starts_with("legacy:"))
}

/// True when the shell dispatcher would ask a person before it runs a system command.
fn asks_first(row: &Row) -> bool {
    row.kind == "sys"
        && std::env::var_os("HS_CALLER").is_none_or(|caller| caller.is_empty())
        && (std::io::stdout().is_terminal() || std::env::var_os("HS_FORCE_TTY").is_some())
}

/// What the front does with the typed words.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// Run this script with these arguments.
    Run {
        script: String,
        args: Vec<String>,
        plain: bool,
    },
    /// Let the shell dispatcher do it.
    Shell,
}

fn plan(rows: &[Row], typed: &[String]) -> Plan {
    let first = typed.first().map(String::as_str);
    let second = typed.get(1).map(String::as_str);
    let package_row = first == Some("ext") || (first == Some("sys") && second == Some("ext"));
    let special = matches!(first, None | Some("help" | "-h" | "--help"))
        || (first == Some("sys") && matches!(second, Some("registry" | "complete")));
    if package_row || special {
        return Plan::Shell;
    }
    let Some(found) = resolve::find_row(rows, typed) else {
        return Plan::Shell;
    };
    let rest = typed.get(found.consumed..).unwrap_or_default();
    if needs_shell(found.row)
        || asks_first(found.row)
        || resolve::extra_guard(found.row, rest).is_err()
    {
        return Plan::Shell;
    }
    Plan::Run {
        script: found.row.script.clone(),
        args: resolve::build_args(found.row, &found.values, rest),
        plain: found.row.kind == "sys",
    }
}

fn debug(config: &Config, what: &str) {
    if log::enabled(Level::Debug, config.log_level()) {
        let line = log::format(Level::Debug, "front", &[("path", what)]);
        // a lost debug line is not worth stopping the command
        crate::output::error_line(line).unwrap_or_default();
    }
}

/// Replaces this program with `program`; only an error returns.
fn exec(mut command: Command) -> Error {
    Error::failed(format!(
        "cannot start {}",
        command.get_program().to_string_lossy()
    ))
    .because(command.exec())
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    config.require_scripts()?;
    let shell = config
        .script_path("lib/hs.sh")
        .ok_or_else(|| Error::missing(format!("the scripts folder of {PROGRAM} is not set")))?;
    let rows = registry::load(config)?;
    match plan(&rows, args) {
        Plan::Shell => {
            debug(config, "shell");
            let mut command = Command::new("bash");
            command.arg(shell).args(args);
            Err(exec(command))
        }
        Plan::Run {
            script,
            args,
            plain,
        } => {
            debug(config, "plain");
            let file = config
                .script_path(&script)
                .ok_or_else(|| Error::missing("the scripts folder is not set"))?;
            let mut command = Command::new("bash");
            command.arg(file).args(args);
            if plain {
                command.env("HS_PLAIN", "1");
            }
            Err(exec(command))
        }
    }
}

#[cfg(test)]
mod tests;
