//! `preset list`: the presets as `hs sys preset list` prints them (`--list` of scripts/preset.sh, `sysrows` of scripts/preset.py): name,
//! title, description and the capabilities of the `[machine]` table (space separated), tab separated, never translated, `-` for an empty
//! field. The lines are those of the script, byte for byte (tests/preset-rust.sh compares them). Read only.

use crate::ops::{Caller, Declaration, Field, NoInput, Operation, Read, Role, SysLines, Target};
use crate::system::{Host, PresetFile};
use crate::{Error, Result};
use toml::{Table, Value};

/// The operation `preset list`.
pub(crate) struct PresetList;

/// The lines, each ended by a newline.
pub(crate) struct PresetRows(String);

impl SysLines for PresetRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for PresetList {
    type Input = NoInput;
    type Output = PresetRows;

    const DECLARATION: Declaration = Declaration {
        name: "preset list",
        summary: "The presets: ready-made choices for a server",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<PresetRows> {
        let mut lines = String::new();
        for file in host.presets().files()? {
            lines.push_str(&row(&file)?);
        }
        Ok(PresetRows(lines))
    }
}

/// What Python's `" ".join(text.split())` makes of a text: runs of white space are one space, the ends are cut.
fn squeeze(text: &str) -> String {
    text.split(|character: char| {
        character.is_whitespace() || ('\x1c'..='\x1f').contains(&character)
    })
    .filter(|word| !word.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

fn dash(text: &str) -> String {
    let squeezed = squeeze(text);
    if squeezed.is_empty() {
        "-".to_string()
    } else {
        squeezed
    }
}

/// A text the preset has under `key`; empty when it has none. Any other kind of value is no preset.
fn text_of<'a>(table: &'a Table, key: &str, preset: &str) -> Result<&'a str> {
    match table.get(key) {
        None => Ok(""),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(Error::failed(format!(
            "preset {preset}: {key} is not a text"
        ))),
    }
}

/// The capabilities of the `[machine]` table; none when it has no list of them.
fn capabilities_of<'a>(table: &'a Table, preset: &str) -> Result<Vec<&'a str>> {
    let machine = match table.get("machine") {
        None => return Ok(Vec::new()),
        Some(Value::Table(machine)) => machine,
        // the script asks it for `capabilities` and ends in an error
        Some(_) => {
            return Err(Error::failed(format!(
                "preset {preset}: machine is not a table"
            )));
        }
    };
    let Some(Value::Array(list)) = machine.get("capabilities") else {
        return Ok(Vec::new());
    };
    list.iter()
        .map(|item| {
            item.as_str().ok_or_else(|| {
                Error::failed(format!("preset {preset}: a capability is not a text"))
            })
        })
        .collect()
}

fn row(file: &PresetFile) -> Result<String> {
    let name = file.name.as_str();
    let table: Table = file
        .text
        .parse()
        .map_err(|error| Error::failed(format!("preset {name}: {error}")))?;
    let title = text_of(&table, "title", name)?;
    let title = if title.is_empty() { name } else { title };
    let description = text_of(&table, "description", name)?;
    let capabilities = capabilities_of(&table, name)?;
    Ok(format!(
        "{}\t{}\t{}\t{}\n",
        dash(name),
        dash(title),
        dash(description),
        dash(&capabilities.join(" "))
    ))
}

/// The preset reads, kept apart so that the list in `ops::all` stays short.
pub(crate) fn operations() -> Vec<Operation> {
    vec![Operation::read::<PresetList>()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, text: &str) -> PresetFile {
        PresetFile {
            name: name.to_string(),
            text: text.to_string(),
        }
    }

    #[test]
    fn a_preset_without_a_title_has_its_name_and_dashes_for_the_rest() {
        assert_eq!(row(&file("x", "")).unwrap(), "x\tx\t-\t-\n");
    }

    #[test]
    fn white_space_is_squeezed_and_capabilities_are_joined() {
        let text = "title = \"A  B\"\ndescription = \"one\\n two\\t three \"\n[machine]\ncapabilities = [\"a\", \"b c\"]\n";
        assert_eq!(
            row(&file("p", text)).unwrap(),
            "p\tA B\tone two three\ta b c\n"
        );
    }

    #[test]
    fn something_that_is_no_text_or_no_toml_is_refused() {
        assert!(row(&file("p", "title = 5")).is_err());
        assert!(row(&file("p", "this is not toml")).is_err());
        assert!(row(&file("p", "[machine]\ncapabilities = [1]")).is_err());
        assert!(row(&file("p", "machine = 5")).is_err());
    }

    #[test]
    fn a_capabilities_value_that_is_no_list_counts_as_none() {
        assert_eq!(
            row(&file("p", "[machine]\ncapabilities = \"x\"")).unwrap(),
            "p\tp\t-\t-\n"
        );
    }
}
