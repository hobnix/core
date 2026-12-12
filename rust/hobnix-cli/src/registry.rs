//! The command list `scripts/lib/registry.tsv`, read as typed rows, and `hobnix registry`, which prints it as `hs sys registry` does.
//!
//! This reads the core file only. The `commands.tsv` of the enabled packages is merged in by `scripts/lib/registry-load.sh` for now, so the
//! row `hs sys registry` still runs that script; this module is the reader the Rust front (help, completion, dispatch) is built on.

use hobnix_core::system::Config;
use hobnix_core::{Error, Result};
use std::path::PathBuf;

/// The header line of `hs sys registry`.
const HEADER: &str = "kind\tpath\tscript\targs";

/// One row of the registry: the first four columns are the contract with the dispatcher, the rest is help and flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) kind: String,
    pub(crate) path: String,
    pub(crate) script: String,
    pub(crate) args: String,
}

/// The rows of a registry text. Comment lines (`#`) and empty lines are left out; a carriage return at the end of a line is dropped.
///
/// # Errors
/// `Failed` for a row with fewer than four columns, naming its line.
pub(crate) fn parse(text: &str) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut columns = line.split('\t');
        let (Some(kind), Some(path), Some(script), Some(args)) = (
            columns.next(),
            columns.next(),
            columns.next(),
            columns.next(),
        ) else {
            return Err(Error::failed(format!(
                "registry line {} has fewer than four columns",
                index.saturating_add(1)
            )));
        };
        rows.push(Row {
            kind: kind.to_string(),
            path: path.to_string(),
            script: script.to_string(),
            args: args.to_string(),
        });
    }
    Ok(rows)
}

/// The text of `hs sys registry` for these rows.
pub(crate) fn render(rows: &[Row]) -> String {
    let mut lines = vec![HEADER.to_string()];
    lines.extend(
        rows.iter()
            .map(|row| [&*row.kind, &*row.path, &*row.script, &*row.args].join("\t")),
    );
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// The registry file: `HS_REGISTRY` (a test knob of registry-load.sh), else `lib/registry.tsv` of `HS_SCRIPTS`.
fn file(config: &Config) -> Result<PathBuf> {
    config
        .registry_file()
        .map(PathBuf::from)
        .ok_or_else(|| Error::missing("HS_SCRIPTS is not set (run it through hs)"))
}

/// `hobnix registry`: the rows of the core registry as `hs sys registry` prints them (without the rows of packages).
pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if !args.is_empty() {
        return Err(Error::refused("usage: hobnix registry"));
    }
    let path = file(config)?;
    let text = std::fs::read_to_string(&path).map_err(|error| {
        Error::missing(format!("cannot read {}", path.display())).because(error)
    })?;
    crate::output::answer(&render(&parse(&text)?))?;
    Ok(hobnix_core::EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_empty_lines_are_left_out() -> Result<()> {
        let rows = parse("# kind\tpath\n\nuser\tbackup\tbackup.sh\t-\thelp\n")?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.first().map(|r| r.path.as_str()), Some("backup"));
        Ok(())
    }

    #[test]
    fn a_carriage_return_is_dropped() -> Result<()> {
        let rows = parse("user\ta\ta.sh\t-\r\n")?;
        assert_eq!(rows.first().map(|r| r.args.as_str()), Some("-"));
        Ok(())
    }

    #[test]
    fn a_short_row_names_its_line() {
        let error = parse("# c\nuser\ta\n").err().map(|e| e.to_string());
        assert!(error.is_some_and(|text| text.contains("line 2")));
    }

    #[test]
    fn the_text_has_the_header_and_four_columns() {
        let row = Row {
            kind: "sys".into(),
            path: "x y".into(),
            script: "rust:z".into(),
            args: "list".into(),
        };
        assert_eq!(
            render(&[row]),
            "kind\tpath\tscript\targs\nsys\tx y\trust:z\tlist\n"
        );
    }
}
