//! `hobnix help [--all]`: the grouped list of the commands, as `hs help [--all]` prints it (plain form). Without `--all` the commands of
//! a capability that is off are left out. `hs help <words>` and `hs help --search` stay in the shell dispatcher.

use crate::registry::{self, Row};
use crate::ui::Ui;
use hobnix_core::capability::Capabilities;
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, Error, Result};
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix help [--all]";

/// The first `# <key>: ` line of a script, as `header` of scripts/lib/hs.sh finds it. A `rust:` script has none; nor has a script
/// that cannot be read.
fn header(config: &Config, script: &str, key: &str) -> String {
    if script.starts_with("rust:") {
        return String::new();
    }
    let Some(path): Option<PathBuf> = config.script_path(script) else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let prefix = format!("# {key}: ");
    text.lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()))
        .unwrap_or_default()
        .to_string()
}

/// The English description: the row's, else the `# help:` line of its script.
fn description(config: &Config, row: &Row) -> String {
    if row.help == "-" {
        header(config, &row.script, "help")
    } else {
        row.help.clone()
    }
}

fn write_list(config: &Config, rows: &[Row], all: bool, ui: &mut Ui<'_>) -> std::io::Result<()> {
    let capabilities = Capabilities::from_config(config);
    ui.help_usage("usage: hs <command> [args]")?;
    ui.help_section("commands:")?;
    let mut group = "";
    for row in rows.iter().filter(|row| row.kind == "user") {
        if row.has_flag("nohelp") {
            continue;
        }
        if !all
            && row
                .capability()
                .is_some_and(|name| !capabilities.is_on(name))
        {
            continue;
        }
        let first = row.path.split(' ').next().unwrap_or_default();
        if first != group {
            if !group.is_empty() {
                ui.blank()?;
            }
            group = first;
        }
        let arguments = if row.help == "-" {
            header(config, row.doc_script(), "args")
        } else {
            String::new()
        };
        ui.help_item(&row.path, &description(config, row), Some(&arguments))?;
    }
    ui.help_item("help [--all]", "show this list", None)?;
    if all {
        ui.help_section("system commands (for the interface and timers):")?;
        for row in rows.iter().filter(|row| row.kind == "sys") {
            ui.help_item(&row.path, &description(config, row), None)?;
        }
    }
    Ok(())
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let all = match args {
        [] => false,
        [word] if word == "--all" => true,
        _ => return Err(Error::refused(USAGE)),
    };
    let rows = registry::load(config)?;
    let mut bytes = Vec::new();
    write_list(config, &rows, all, &mut Ui::new(&mut bytes))
        .map_err(|error| Error::failed("cannot build the list").because(error))?;
    crate::output::answer(&String::from_utf8_lossy(&bytes))?;
    Ok(EXIT_OK)
}
