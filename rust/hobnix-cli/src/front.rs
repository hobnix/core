//! `hobnix front <words...>`: what the front of the `hs` commands does with the typed words (#1428, step P5). It does not start
//! anything itself: only `hobnix_core::system` starts programs (ADR 0036 SA1), and a process that replaces itself with the script is
//! not among its primitives yet (an open question for the owner). So it prints the **plan**, and the launcher runs it.
//!
//! The plan is NUL separated words: `plain` or `shell`; `1` when the command is a system command and runs with `HS_PLAIN=1`, else `0`;
//! then the program and its arguments (`bash <script> <args...>`). `plain` is a row of the core registry, found as `find_row` of
//! scripts/lib/hs.sh finds it, that is a script run with the arguments `build_args` makes: no `long`, `changes`, `legacy:` or `proto`
//! flag, no `rust:` script, no package row (`ext ...`), no refusal by `extra_guard`, and no question to a person at a terminal
//! (`sys_guard`). Everything else, and every command word that is not a row, is `shell`: `bash lib/hs.sh <words>` unchanged, which
//! prints the refusals and asks the questions. Neither plan needs a daemon: the front works with `hobnixd` stopped.

use crate::registry::{self, Row};
use crate::resolve;
use hobnix_core::log::{self, Level};
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, Error, Result};
use std::io::IsTerminal;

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

/// True when a person is at a terminal and no caller is named: the shell dispatcher then asks before it runs a system command.
fn person_at_terminal() -> bool {
    std::env::var_os("HS_CALLER").is_none_or(|caller| caller.is_empty())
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

/// What to do with `typed`. `person_here`: see [`person_at_terminal`].
fn plan(rows: &[Row], typed: &[String], person_here: bool) -> Plan {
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
        || (found.row.kind == "sys" && person_here)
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

/// The plan as the launcher reads it.
fn render(mode: &str, plain: bool, program: &[String]) -> String {
    let mut words = vec![mode.to_string(), if plain { "1" } else { "0" }.to_string()];
    words.extend(program.iter().cloned());
    let mut text = words.join("\0");
    text.push('\0');
    text
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    config.require_scripts()?;
    let shell = config
        .script_path("lib/hs.sh")
        .ok_or_else(|| Error::missing(format!("the scripts folder of {PROGRAM} is not set")))?;
    let rows = registry::load(config)?;
    let text = match plan(&rows, args, person_at_terminal()) {
        Plan::Shell => {
            debug(config, "shell");
            let mut program = vec!["bash".to_string(), shell.to_string_lossy().into_owned()];
            program.extend(args.iter().cloned());
            render("shell", false, &program)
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
            let mut program = vec!["bash".to_string(), file.to_string_lossy().into_owned()];
            program.extend(args);
            render("plain", plain, &program)
        }
    };
    crate::output::answer(&text)?;
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests;
