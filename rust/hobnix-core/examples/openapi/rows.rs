//! The `sys` rows of the registry files and the shapes of docs/api/sys.toml.

use std::path::Path;

/// The roles of ADR 0012, ordered: each includes the one before.
pub(crate) const ROLES: [&str; 3] = ["viewer", "app-manager", "admin"];

/// A `sys` row.
pub(crate) struct Row {
    /// The words after `sys`.
    pub(crate) words: Vec<String>,
    pub(crate) script: String,
    pub(crate) args: String,
    pub(crate) help: String,
    pub(crate) flags: Vec<String>,
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn parse(text: &str) -> Vec<Row> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut cells = line.split('\t');
            if cells.next() != Some("sys") {
                return None;
            }
            let mut next = || cells.next().unwrap_or("").to_string();
            let (words, script, args, help) = (next(), next(), next(), next());
            let (_, flags) = (next(), next());
            Some(Row {
                words: words
                    .split_whitespace()
                    .skip(1)
                    .map(str::to_string)
                    .collect(),
                script,
                args,
                help,
                flags: flags.split(',').map(str::to_string).collect(),
            })
        })
        .collect()
}

/// The rows of `registry`, then those of the in-tree packages (capabilities/<name>/commands.tsv) in the order of the folder names.
pub(crate) fn all(root: &Path, registry: &Path) -> Result<Vec<Row>, String> {
    let mut rows = parse(&read(registry)?);
    let base = root.join("capabilities");
    let mut names: Vec<String> = std::fs::read_dir(&base)
        .map_err(|error| format!("capabilities: {error}"))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        let file = base.join(&name).join("commands.tsv");
        if !file.is_file() {
            continue;
        }
        for mut row in parse(&read(&file)?) {
            // a file inside the package folder: the help text is looked up under scripts/
            if let Some(inside) = row.script.strip_prefix("@/") {
                row.script = format!("../capabilities/{name}/{inside}");
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

/// The `# help:` line of a script, or empty.
pub(crate) fn script_help(root: &Path, script: &str) -> String {
    std::fs::read_to_string(root.join("scripts").join(script))
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix("# help:")
                    .map(|help| help.trim().to_string())
            })
        })
        .unwrap_or_default()
}
