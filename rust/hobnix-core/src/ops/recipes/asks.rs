//! `recipes asks`: the questions a recipe wants answered. The lines are those of scripts/recipe-asks.sh, byte for byte
//! (tests/recipes-asks-rust.sh compares them), with the question where it runs of scripts/lib/recipe-runs.sh.

use super::steps::RECIPE_FIELDS;
use super::{RecipeInput, recipe_of};
use crate::Result;
use crate::ops::docker::is_state_on;
use crate::ops::{Caller, Declaration, Field, Read, Role, SysLines, Target};
use crate::system::Host;

/// The operation `recipes asks`.
pub(crate) struct RecipesAsks;

/// The lines, each ended by a newline.
pub(crate) struct AskRows(String);

impl SysLines for AskRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for RecipesAsks {
    type Input = RecipeInput;
    type Output = AskRows;

    const DECLARATION: Declaration = Declaration {
        name: "recipes asks",
        summary: "The questions a recipe wants answered before it runs",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = RECIPE_FIELDS;

    fn targets(_input: &RecipeInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &RecipeInput, host: &Host) -> Result<AskRows> {
        let recipe = recipe_of(input, host, "asks")?;
        let container = input
            .container
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(&input.recipe);
        let mut lines: Vec<String> = recipe
            .run_script
            .split('\n')
            .filter_map(|line| line.strip_prefix("# ask: "))
            .map(str::to_string)
            .collect();
        lines.extend(runs_question(&recipe.run_script, container, host)?);
        let mut text = String::new();
        for line in &lines {
            if let Some(row) = row_of(line) {
                text.push_str(&row);
                text.push('\n');
            }
        }
        let input_line = recipe
            .run_script
            .split('\n')
            .find_map(|line| line.strip_prefix("# input: "))
            .filter(|line| !line.is_empty())
            .unwrap_or("none");
        text.push_str("input\t");
        text.push_str(input_line);
        text.push('\n');
        Ok(AskRows(text))
    }
}

/// The first six fields of `KEY|label|kind|default|pattern|when`, the last three written `-` when empty; none for a line with fewer than
/// three fields.
fn row_of(line: &str) -> Option<String> {
    let fields: Vec<&str> = line.split('|').collect();
    if fields.len() < 3 {
        return None;
    }
    let mut shown: Vec<&str> = Vec::new();
    for place in 0..6 {
        let field = fields.get(place).copied().unwrap_or("");
        shown.push(if place >= 3 && field.is_empty() {
            "-"
        } else {
            field
        });
    }
    Some(shown.join("\t"))
}

/// `recipe_runs`: the words `lxc`, `docker` and `vm` of the first `# runs:` line, each once; `lxc` when there are none.
fn declared_runtimes(script: &str) -> Vec<&str> {
    let line = script
        .split('\n')
        .find_map(|line| line.strip_prefix("# runs:"))
        .unwrap_or("");
    let mut words: Vec<&str> = Vec::new();
    for word in line.split_ascii_whitespace() {
        if matches!(word, "lxc" | "docker" | "vm") && !words.contains(&word) {
            words.push(word);
        }
    }
    if words.is_empty() {
        words.push("lxc");
    }
    words
}

/// The runtime the answers file of the instance recorded: its last `RUNS=` line.
fn saved_runtime(app: &str, host: &Host) -> Result<String> {
    let text = host.recipes().state_text(&format!("recipe-{app}.conf"))?;
    Ok(text
        .as_deref()
        .and_then(|text| {
            text.split('\n')
                .rev()
                .find_map(|line| line.strip_prefix("RUNS="))
        })
        .unwrap_or("")
        .to_string())
}

/// `recipe_runs_default`: an instance that is there keeps its runtime; else docker while Docker is on; else the first of lxc, docker, the
/// first one declared.
fn default_runtime(declared: &[&str], app: &str, saved: &str, host: &Host) -> Result<String> {
    let has = |word: &str| declared.contains(&word);
    if has("lxc") && (saved == "lxc" || instance_is_there(app, host)) {
        return Ok("lxc".to_string());
    }
    if has("docker") && (saved == "docker" || is_state_on(host)?) {
        return Ok("docker".to_string());
    }
    for word in ["lxc", "docker"] {
        if has(word) {
            return Ok(word.to_string());
        }
    }
    Ok(declared.first().copied().unwrap_or("lxc").to_string())
}

/// `incus info <app>` ends well.
fn instance_is_there(app: &str, host: &Host) -> bool {
    host.incus()
        .instances()
        .is_ok_and(|all| all.iter().any(|instance| instance.name == app))
}

/// `recipe_runs_ask`: the question where the app runs, when the recipe may run in more than one place.
fn runs_question(script: &str, app: &str, host: &Host) -> Result<Option<String>> {
    let declared = declared_runtimes(script);
    let saved = saved_runtime(app, host)?;
    let default = default_runtime(&declared, app, &saved, host)?;
    let mut offered = default.clone();
    for word in &declared {
        if *word == default {
            continue;
        }
        // docker is offered only while Docker is on, or when the app already runs there
        if *word == "docker" && saved != "docker" && !is_state_on(host)? {
            continue;
        }
        offered.push(',');
        offered.push_str(word);
    }
    if !offered.contains(',') {
        return Ok(None);
    }
    Ok(Some(format!(
        "RUNS|Where it runs (lxc: its own container, docker: inside the Docker container, vm: its own virtual machine)|choice:{offered}|{default}||"
    )))
}
