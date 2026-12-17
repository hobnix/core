//! What `check_key` of scripts/config-change.sh finds out about one option and its new value: the option, the checked value, and what the
//! file or the settings file says of it now. `config set` and `config apply` both plan from it.

use super::check::{Checked, checked};
use super::refusal::{ConfigRefusal, refuse};
use super::{ListedOption, all_options, kind, machine_lines, machine_values};
use crate::Result;
use crate::system::Host;

/// The option, found among those of the schema and of the installed packages that the interface may change.
fn find(key: &str, host: &Host) -> Result<ListedOption> {
    let option = all_options(host)?
        .into_iter()
        .find(|option| option.key == key)
        .filter(|option| option.settable);
    let Some(option) = option else {
        return Err(refuse(
            ConfigRefusal::NotSettable,
            format!(
                "'{key}' can not be changed from the interface (edit machine.toml on the server)."
            ),
        ));
    };
    Ok(option)
}

/// What `check_key` reads of the file: whether it has the option and the value as `machine_get` prints it, a list on one line.
fn current(option: &ListedOption, text: &str) -> (bool, String) {
    let lines = machine_lines(text, &option.key);
    let is_set = lines.is_some();
    let old = lines.unwrap_or_default();
    if kind(&option.example) == "list" {
        return (
            is_set,
            old.replace('\n', " ").trim_end_matches(' ').to_string(),
        );
    }
    (is_set, old)
}

/// Everything the plan and the apply both need: the option, the checked value and the state of the file.
pub(super) struct Prepared {
    pub(super) checked: Checked,
    pub(super) is_setting: bool,
    pub(super) is_set: bool,
    pub(super) old: String,
}

pub(super) fn prepare(key: &str, value: &str, host: &Host) -> Result<Prepared> {
    let option = find(key, host)?;
    let Some(text) = host.machine().current_text()? else {
        return Err(refuse(
            ConfigRefusal::NoMachineToml,
            "There is no machine.toml on this server.",
        ));
    };
    // the listing of the options fails on a file that does not parse, so the script finds no option
    if machine_values(Some(&text)).is_err() {
        return Err(refuse(
            ConfigRefusal::KeyUnknown,
            format!("'{key}' is not an option of machine.toml.example."),
        ));
    }
    let checked_value = checked(&option, key, value)?;
    if option.store == "settings" {
        return prepare_setting(key, value, &option, checked_value, host);
    }
    let (is_set, old) = current(&option, &text);
    if checked_value.is_off {
        if !is_set {
            return Err(refuse(
                ConfigRefusal::NotSet,
                format!("'{key}' is not set already."),
            ));
        }
    } else {
        // a list is compared as the words of its numbers: `[100, 199]` is `100 199`
        let wanted = if kind(&option.example) == "list" {
            checked_value.toml.replace(['[', ']', ','], "")
        } else {
            value.to_string()
        };
        if is_set && old == wanted {
            return Err(refuse(
                ConfigRefusal::Unchanged,
                format!("'{key}' is {value} already."),
            ));
        }
    }
    Ok(Prepared {
        checked: checked_value,
        is_setting: false,
        is_set,
        old,
    })
}

/// The state of a runtime setting: its value (also from the old file of `/etc/hs`) and whether it has a file of its own.
fn prepare_setting(
    key: &str,
    value: &str,
    option: &ListedOption,
    checked_value: Checked,
    host: &Host,
) -> Result<Prepared> {
    let parts = host.parts();
    let is_set = parts.has_setting_file(key)?;
    let old = parts
        .setting_with_legacy(key, &option.legacy)?
        .unwrap_or_default();
    if checked_value.is_off {
        if !is_set {
            return Err(refuse(
                ConfigRefusal::NotSet,
                format!("'{key}' is not set already."),
            ));
        }
    } else if is_set && old == value {
        return Err(refuse(
            ConfigRefusal::Unchanged,
            format!("'{key}' is {value} already."),
        ));
    }
    Ok(Prepared {
        checked: checked_value,
        is_setting: true,
        is_set,
        old,
    })
}

impl Prepared {
    /// The step of the plan for this option: what is done to machine.toml or to the file of the setting (`step_line` of the script).
    pub(super) fn step(&self, key: &str, value: &str, host: &Host) -> Result<String> {
        if self.is_setting {
            if self.checked.is_off {
                return Ok(format!(
                    "remove the setting {key}; the default applies again"
                ));
            }
            let path = host
                .parts()
                .setting_path(key)?
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            return Ok(format!("write {key} = {value} to {path}"));
        }
        Ok(if self.checked.is_off {
            let was = if self.old.is_empty() {
                "set"
            } else {
                &self.old
            };
            format!("comment {key} out in machine.toml (it was {was}); the default applies again")
        } else if self.is_set {
            format!("change {key} in machine.toml from {} to {value}", self.old)
        } else {
            format!("switch {key} on in machine.toml with the value {value}")
        })
    }
}
