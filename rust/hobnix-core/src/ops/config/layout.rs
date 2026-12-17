//! `machine.toml` in the layout of `machine.toml.example` (`machine-toml.py sync`): the example is paragraphs separated by blank lines, each
//! with at most one option (its last line `name = ...` or `# name = ...`, which runs to the end of the paragraph); the file is written anew
//! from the example with the values of the user, so that `diff machine.toml machine.toml.example` shows only values.

use crate::system::{EditError, emit};
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use toml::{Table, Value};

/// The box-drawing double line of the section headers.
const SECTION: &str = "═══";
/// How long the title of the closing section is.
const TITLE_WIDTH: usize = 79;
/// The longest description of an option.
const LONGEST_DESCRIPTION: usize = 110;

/// One paragraph of the example or of the file.
#[derive(Debug, Clone)]
pub(super) struct Block {
    lines: Vec<String>,
    /// The option of the paragraph, if there is one.
    key: Option<String>,
    /// Whether the option is on (not commented out).
    is_active: bool,
    /// The line of the option.
    at: usize,
}

/// Why a layout cannot be made.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LayoutError {
    /// The example has an option that is no TOML.
    ExampleBroken(String),
    /// The file does not parse.
    FileUnparsable(String),
    /// A value cannot be written on a line (a date).
    CannotWrite,
    /// The new file would not parse; nothing is written.
    WouldNotParse(String),
    /// The new file would carry other values; nothing is written.
    OtherValues,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::ExampleBroken(why) => write!(f, "the example is broken at {why}"),
            LayoutError::FileUnparsable(why) => write!(f, "the file does not parse: {why}"),
            LayoutError::CannotWrite => f.write_str("cannot write a value of this type"),
            LayoutError::WouldNotParse(why) => {
                write!(f, "the new file would not parse ({why}); nothing written")
            }
            LayoutError::OtherValues => {
                f.write_str("the new file would carry other values; nothing written")
            }
        }
    }
}

impl Error for LayoutError {}

impl From<EditError> for LayoutError {
    fn from(_: EditError) -> LayoutError {
        LayoutError::CannotWrite
    }
}

/// What a sync found and would write.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Synced {
    /// The options the example has and the file does not, with what they are: key and description.
    pub(crate) new: Vec<(String, String)>,
    /// The keys the file has and the example does not.
    pub(crate) unknown: Vec<String>,
    /// How the file would change.
    pub(crate) result: Change,
    /// The text of the file after the sync.
    pub(crate) text: String,
}

/// How a sync changes the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// The file is in the layout already.
    Same,
    /// The file is written anew.
    Changed,
    /// There was no file.
    Created,
}

fn assignment(line: &str) -> Option<(bool, &str)> {
    let (is_active, rest) = match line.strip_prefix("# ") {
        Some(rest) => (false, rest),
        None => (true, line),
    };
    let mut end = 0;
    for (index, letter) in rest.char_indices() {
        let is_name = if index == 0 {
            letter.is_ascii_alphabetic()
        } else {
            letter.is_ascii_alphanumeric()
        };
        if !is_name {
            break;
        }
        end = index + letter.len_utf8();
    }
    let name = rest.get(..end).filter(|name| !name.is_empty())?;
    rest.get(end..)?
        .starts_with(" = ")
        .then_some((is_active, name))
}

/// `re.split(r'\n[ \t]*\n', text)`: the pieces between a line end, blanks and the next line end; the second line end is used up.
fn split_at_blank_lines(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes.get(index) == Some(&b'\n') {
            let mut end = index + 1;
            while matches!(bytes.get(end), Some(b' ' | b'\t')) {
                end += 1;
            }
            if bytes.get(end) == Some(&b'\n') {
                pieces.push(text.get(start..index).unwrap_or_default().to_string());
                start = end + 1;
                index = start;
                continue;
            }
        }
        index += 1;
    }
    pieces.push(text.get(start..).unwrap_or_default().to_string());
    pieces
}

/// `split_blocks`: the paragraphs of a text.
fn split_blocks(text: &str) -> Vec<String> {
    let text = text.trim_matches('\n');
    if text.is_empty() {
        return Vec::new();
    }
    split_at_blank_lines(text)
}

/// `parse_block`: the option of a paragraph is its last line that reads `name = ...` or `# name = ...`.
fn parse_block(block: &str) -> Block {
    let lines: Vec<String> = block.split('\n').map(str::to_string).collect();
    let hit = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            assignment(line).map(|(is_active, name)| (index, is_active, name.to_string()))
        })
        .next_back();
    match hit {
        Some((at, is_active, key)) => Block {
            lines,
            key: Some(key),
            is_active,
            at,
        },
        None => Block {
            lines,
            key: None,
            is_active: false,
            at: 0,
        },
    }
}

fn parse_layout(text: &str) -> Vec<Block> {
    split_blocks(text)
        .iter()
        .map(|block| parse_block(block))
        .collect()
}

/// `describe`: the first line of prose above the option.
fn describe(block: &Block) -> String {
    for line in block.lines.iter().take(block.at) {
        let text = line.trim_start_matches('#').trim();
        if !text.is_empty() && !text.contains(SECTION) {
            return text.chars().take(LONGEST_DESCRIPTION).collect();
        }
    }
    String::new()
}

/// `example_values`: every option of the example must be TOML.
fn check_example(blocks: &[Block]) -> Result<(), LayoutError> {
    for block in blocks {
        let Some(key) = &block.key else {
            continue;
        };
        let statement = block
            .lines
            .iter()
            .skip(block.at)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let statement = if block.is_active {
            statement
        } else {
            statement.chars().skip(2).collect()
        };
        let parsed = toml::from_str::<Table>(&statement).map_err(|error| error.to_string());
        match parsed {
            Ok(table) if table.contains_key(key) => {}
            Ok(_) => return Err(LayoutError::ExampleBroken(format!("{key}: no such key"))),
            Err(why) => return Err(LayoutError::ExampleBroken(format!("{key}: {why}"))),
        }
    }
    Ok(())
}

/// `build`: the example with the values of the file put in; the keys the example does not know go into a closing section.
fn build(example: &[Block], values: &Table) -> Result<(String, Vec<String>), LayoutError> {
    let mut parts: Vec<String> = Vec::new();
    for block in example {
        match block
            .key
            .as_ref()
            .and_then(|key| values.get(key).map(|value| (key, value)))
        {
            Some((key, value)) => {
                let mut lines: Vec<String> = block.lines.iter().take(block.at).cloned().collect();
                lines.push(emit(key, value, false)?.join("\n"));
                parts.push(lines.join("\n"));
            }
            None => parts.push(block.lines.join("\n")),
        }
    }
    let known: BTreeSet<&str> = example
        .iter()
        .filter_map(|block| block.key.as_deref())
        .collect();
    let unknown: Vec<String> = values
        .keys()
        .filter(|key| !known.contains(key.as_str()))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        let title = format!("# {SECTION} Not in the example ");
        let missing = TITLE_WIDTH.saturating_sub(title.chars().count());
        parts.push(format!("{title}{}", "═".repeat(missing)));
        parts.push(
            "# These keys are not in machine.toml.example (a typo, or an option that was removed).\n# They are kept here and do nothing unless configuration.nix still reads them."
                .to_string(),
        );
        for key in &unknown {
            if let Some(value) = values.get(key) {
                parts.push(emit(key, value, false)?.join("\n"));
            }
        }
    }
    Ok((parts.join("\n\n") + "\n", unknown))
}

/// `sync EXAMPLE FILE`: what the file would be in the layout of the example. `file` is the text of machine.toml, None when there is none.
///
/// # Errors
///
/// [`LayoutError`] when the example or the file is no TOML, or the new file would not hold the same values.
pub(crate) fn sync(example: &str, file: Option<&str>) -> Result<Synced, LayoutError> {
    let example_blocks = parse_layout(&example.replace("\r\n", "\n"));
    check_example(&example_blocks)?;
    let old_text = file.map(|text| text.replace("\r\n", "\n"));
    let (values, known) = match &old_text {
        Some(text) => {
            let values = toml::from_str::<Table>(text)
                .map_err(|error| LayoutError::FileUnparsable(error.to_string()))?;
            let known: BTreeSet<String> = parse_layout(text)
                .into_iter()
                .filter_map(|block| block.key)
                .collect();
            (values, known)
        }
        None => (Table::new(), BTreeSet::new()),
    };
    let (text, unknown) = build(&example_blocks, &values)?;
    let back = toml::from_str::<Table>(&text)
        .map_err(|error| LayoutError::WouldNotParse(error.to_string()))?;
    if values
        .iter()
        .any(|(key, value): (&String, &Value)| back.get(key) != Some(value))
    {
        return Err(LayoutError::OtherValues);
    }
    let new = if old_text.is_some() {
        example_blocks
            .iter()
            .filter_map(|block| {
                let key = block.key.as_ref()?;
                (!known.contains(key)).then(|| (key.clone(), describe(block)))
            })
            .collect()
    } else {
        Vec::new()
    };
    let result = match &old_text {
        Some(old) if *old == text => Change::Same,
        Some(_) => Change::Changed,
        None => Change::Created,
    };
    Ok(Synced {
        new,
        unknown,
        result,
        text,
    })
}
