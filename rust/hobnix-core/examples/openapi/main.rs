//! The generator of docs/api/openapi.json and of the role tables (ADR 0037 rule 20, ADR 0039 rule 15). A developer and CI tool, not
//! part of any package.
//!
//! ```text
//! cargo run -p hobnix-core --example openapi -- write    regenerate the three files
//! cargo run -p hobnix-core --example openapi -- check [--registry F] [--shapes F]    change nothing, exit 1 when one is stale
//! ```
//!
//! Sources: the `sys` rows of scripts/lib/registry.tsv and capabilities/*/commands.tsv, docs/api/sys.toml (field shapes and roles),
//! the allowlists and the route table of hobnix-core, scripts/lib/api-level. The output files are generated: never edit them by hand.

mod check;
mod rows;
mod shape;
mod sys;
mod web;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The command that regenerates the files, as the messages and the file headers name it.
const WRITE: &str = "cargo run -p hobnix-core --example openapi -- write";

fn say(text: &str) {
    // nothing can be done when stderr itself is gone
    if writeln!(std::io::stderr(), "{text}").is_err() {}
}

/// The three files and what they must hold.
fn outputs(
    root: &Path,
    registry: &Path,
    shapes: &Path,
) -> Result<[(&'static str, String); 3], String> {
    let (document, table) = sys::build(root, registry, shapes)?;
    Ok([
        ("docs/api/openapi.json", document),
        ("docs/adr/0012-roles-sys-rows.tsv", table.clone()),
        // the same table where the web server reads it (the nix package ships scripts/, not docs/)
        ("scripts/lib/sys-roles.tsv", table),
    ])
}

fn run(args: &[String]) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let option = |name: &str, default: &str| {
        args.iter()
            .position(|arg| arg == name)
            .and_then(|at| args.get(at + 1))
            .map_or_else(|| root.join(default), PathBuf::from)
    };
    let write = match args.first().map(String::as_str) {
        Some("write") => true,
        Some("check") => false,
        _ => {
            return Err(format!(
                "usage: write | check [--registry F] [--shapes F] ({WRITE})"
            ));
        }
    };
    let registry = option("--registry", "scripts/lib/registry.tsv");
    let shapes = option("--shapes", "docs/api/sys.toml");
    for (name, want) in outputs(&root, &registry, &shapes)? {
        let path = root.join(name);
        if write {
            std::fs::write(&path, want).map_err(|error| format!("{name}: {error}"))?;
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(want.as_str()) {
            return Err(format!("{name} is stale: run (in rust/) {WRITE}"));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            say(&format!("error: {why}"));
            ExitCode::FAILURE
        }
    }
}
