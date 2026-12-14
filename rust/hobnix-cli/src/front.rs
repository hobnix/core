//! `hobnix front <words...>`: what the front of the `hs` commands does with the typed words (#1428, step P5). It does not start
//! anything itself: only `hobnix_core::system` starts programs (ADR 0036 SA1). So it prints the **plan**, and the launcher runs it.
//!
//! The plan is NUL separated words: the way (`plain`, `change` or `shell`); `1` when the command is a system command and runs with
//! `HS_PLAIN=1`, else `0`; the words typed to find the command, the flags of its row and its path (empty unless the way is `change`);
//! then the program and its arguments (`bash <script> <args...>`). `plain` is a row of the core registry, found as `find_row` of
//! scripts/lib/hs.sh finds it, that is a script run with the arguments `build_args` makes. `change` is the same for a row with the flag
//! `changes`: the launcher runs it, then `after_change` of scripts/lib/after-change.sh (live refresh and audit). A `long` row runs plain
//! unless a person at a terminal would be offered a job (`long_guard`), which is the shell dispatcher's. Everything else is `shell`:
//! `bash lib/hs.sh <words>` unchanged, which prints the refusals and asks the questions: a `legacy:` or `proto` flag, a `rust:` script, a
//! package row (`ext ...`), a refusal by `extra_guard`, a question to a person at a terminal (`sys_guard`), the commands of
//! `front-stays-bash.txt` (ADR 0033 D12). Neither plan needs a daemon: the front works with `hobnixd` stopped.

use crate::registry::{self, Row};
use crate::resolve;
use hobnix_core::log::{self, Level};
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, Error, Result};
use std::io::IsTerminal;

/// The program name people type; the one place that names it (the rename to `hn` is its own milestone, #1381).
const PROGRAM: &str = "hs";

/// The commands that stay bash (ADR 0033 D12), under the scripts folder.
const STAYS_LIST: &str = "lib/front-stays-bash.txt";

/// Flags that need what only the shell dispatcher does: the notice of a moved command, the command protocol of a package, a `rust:`
/// script (which `hs.sh` runs through the `hobnix` program, with a fallback).
fn needs_shell(row: &Row) -> bool {
    row.script.starts_with("rust:")
        || row
            .flags
            .split(',')
            .any(|flag| flag == "proto" || flag.starts_with("legacy:"))
}

/// What `long_guard` of hs.sh decides for a person at a terminal.
#[derive(Debug, PartialEq, Eq)]
enum Offer {
    /// No offer of a job: the arguments stay as they are.
    No,
    /// `--foreground` was typed: it runs here, without that word.
    Foreground(Vec<String>),
    /// The shell dispatcher asks whether to run it as a job.
    Ask,
}

fn long_offer(row: &Row, rest: &[String]) -> Offer {
    // a plan or a help text is not the long work
    if rest
        .iter()
        .any(|word| matches!(word.as_str(), "--dry-run" | "-h" | "--help"))
    {
        return Offer::No;
    }
    // a row with --hs-words takes only --foreground besides --dry-run: the script refuses anything else at once
    if row.args.contains("--hs-words") && rest.iter().any(|word| word != "--foreground") {
        return Offer::No;
    }
    if rest.iter().any(|word| word == "--foreground") {
        return Offer::Foreground(
            rest.iter()
                .filter(|word| *word != "--foreground")
                .cloned()
                .collect(),
        );
    }
    Offer::Ask
}

/// True when a person is at a terminal and no caller is named: the shell dispatcher then asks before it runs a system command. The
/// launcher reads the plan through a pipe, so it says whether its own standard output is a terminal in `HOBNIX_FRONT_TTY` (`1` or `0`);
/// without it this program's own standard output is asked.
fn person_at_terminal() -> bool {
    let terminal = match std::env::var("HOBNIX_FRONT_TTY").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => std::io::stdout().is_terminal(),
    };
    std::env::var_os("HS_CALLER").is_none_or(|caller| caller.is_empty())
        && (terminal || std::env::var_os("HS_FORCE_TTY").is_some())
}

/// True when the typed words start with a command of `front-stays-bash.txt` (ADR 0033 D12), which the front never plans for Rust.
/// The same rule as `front_stays_bash` of scripts/lib/front-stays.sh: one command per line, `*` is any one word, `#` starts a comment.
fn stays_bash(list: &str, typed: &[String]) -> bool {
    list.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            words.len() <= typed.len()
                && words
                    .iter()
                    .zip(typed)
                    .all(|(word, typed_word)| *word == "*" || word == typed_word)
        })
}

/// What the launcher does after a `change` row.
#[derive(Debug, PartialEq, Eq)]
struct After {
    typed: String,
    flags: String,
    path: String,
}

/// What the front does with the typed words.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// Run this script with these arguments; after it, `after_change` when there is an [`After`].
    Run {
        script: String,
        args: Vec<String>,
        plain: bool,
        after: Option<After>,
    },
    /// Let the shell dispatcher do it.
    Shell,
}

/// What to do with `typed`. `person_here`: see [`person_at_terminal`]. `stays`: the text of the list of commands that stay bash.
fn plan(rows: &[Row], typed: &[String], person_here: bool, stays: &str) -> Plan {
    let first = typed.first().map(String::as_str);
    let second = typed.get(1).map(String::as_str);
    let package_row = first == Some("ext") || (first == Some("sys") && second == Some("ext"));
    let special = matches!(first, None | Some("help" | "-h" | "--help"))
        || (first == Some("sys") && matches!(second, Some("registry" | "complete")));
    if package_row || special || stays_bash(stays, typed) {
        return Plan::Shell;
    }
    let Some(found) = resolve::find_row(rows, typed) else {
        return Plan::Shell;
    };
    let mut rest: Vec<String> = typed.get(found.consumed..).unwrap_or_default().to_vec();
    if needs_shell(found.row)
        || (found.row.kind == "sys" && person_here)
        || resolve::extra_guard(found.row, &rest).is_err()
    {
        return Plan::Shell;
    }
    if found.row.has_flag("long") && person_here {
        match long_offer(found.row, &rest) {
            Offer::Ask => return Plan::Shell,
            Offer::Foreground(without) => rest = without,
            Offer::No => {}
        }
    }
    let after = found.row.has_flag("changes").then(|| After {
        typed: typed.get(..found.consumed).unwrap_or_default().join(" "),
        flags: found.row.flags.clone(),
        path: found.row.path.clone(),
    });
    Plan::Run {
        script: found.row.script.clone(),
        args: resolve::build_args(found.row, &found.values, &rest),
        plain: found.row.kind == "sys",
        after,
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
fn render(mode: &str, plain: bool, after: Option<&After>, program: &[String]) -> String {
    let mut words = vec![mode.to_string(), if plain { "1" } else { "0" }.to_string()];
    match after {
        Some(after) => words.extend([after.typed.clone(), after.flags.clone(), after.path.clone()]),
        None => words.extend([String::new(), String::new(), String::new()]),
    }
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
    // an unreadable list sends everything to the shell dispatcher: nothing goes to Rust that cannot be checked
    let stays = config
        .script_path(STAYS_LIST)
        .and_then(|path| std::fs::read_to_string(path).ok());
    let text = match plan(
        &rows,
        args,
        person_at_terminal(),
        stays.as_deref().unwrap_or("*"),
    ) {
        Plan::Shell => {
            debug(config, "shell");
            let mut program = vec!["bash".to_string(), shell.to_string_lossy().into_owned()];
            program.extend(args.iter().cloned());
            render("shell", false, None, &program)
        }
        Plan::Run {
            script,
            args,
            plain,
            after,
        } => {
            debug(config, if after.is_some() { "change" } else { "plain" });
            let file = config
                .script_path(&script)
                .ok_or_else(|| Error::missing("the scripts folder is not set"))?;
            let mut program = vec!["bash".to_string(), file.to_string_lossy().into_owned()];
            program.extend(args);
            render(
                if after.is_some() { "change" } else { "plain" },
                plain,
                after.as_ref(),
                &program,
            )
        }
    };
    crate::output::answer(&text)?;
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests;
