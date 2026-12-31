//! `recipes list`: the app recipes with a description, the instances each one sets up and whether they are there. The lines are those of
//! `--list` of scripts/recipes-list.sh, byte for byte (tests/recipes-list-rust.sh compares them).

use super::users::domain::controller_name;
use crate::ops::{Caller, Declaration, Field, NoInput, Operation, Read, Role, SysLines, Target};
use crate::system::{Host, RecipeFolder};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The operation `recipes list`.
pub(crate) struct RecipesList;

/// The lines, each ended by a newline.
pub(crate) struct RecipeRows(String);

impl SysLines for RecipeRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for RecipesList {
    type Input = NoInput;
    type Output = RecipeRows;

    const DECLARATION: Declaration = Declaration {
        name: "recipes list",
        summary: "The app recipes with the instances they set up and their state",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<RecipeRows> {
        // an Incus that does not answer makes every state `unknown`
        let have: Option<BTreeSet<String>> = host
            .incus()
            .instances()
            .ok()
            .map(|all| all.into_iter().map(|instance| instance.name).collect());
        let mut lines = String::new();
        for recipe in host.recipes().recipes()? {
            let instances = instances_of(&recipe, host)?;
            let state = state_of(&recipe.name, &instances, have.as_ref(), host)?;
            let shown = if instances.is_empty() {
                "-".to_string()
            } else {
                instances.join(",")
            };
            for part in [&recipe.name, &description_of(&recipe), &shown, state] {
                lines.push_str(part);
                lines.push('\t');
            }
            lines.pop();
            lines.push('\n');
        }
        Ok(RecipeRows(lines))
    }
}

/// The names of the recipes that are installed (the `installed` rows of the list).
pub(crate) fn installed_names(host: &Host) -> Result<BTreeSet<String>> {
    let rows = RecipesList::read(&NoInput, host)?.0;
    Ok(rows
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next()?;
            (fields.nth(2) == Some("installed")).then(|| name.to_string())
        })
        .collect())
}

/// The `# recipe:` line, without the name the recipe puts first, with a capital; a fixed text when there is none.
fn description_of(recipe: &RecipeFolder) -> String {
    let name = &recipe.name;
    let line = recipe
        .run_script
        .split('\n')
        .find_map(|line| line.strip_prefix("# recipe: "))
        .unwrap_or("")
        .replace('\r', "");
    let prefix = format!("{name}: ");
    let own = line
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(&prefix));
    let text = if own {
        line.get(prefix.len()..).unwrap_or("")
    } else {
        &line
    };
    let mut letters = text.chars();
    let shown = match letters.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + letters.as_str(),
        None => String::new(),
    };
    if shown.is_empty() {
        format!("App recipe {name} (hs recipe {name})")
    } else {
        shown
    }
}

/// The instances a recipe sets up: its `ct=${RECIPE_NAME:-X}` line (or `app=`), or a fixed answer; `docker` for an app that runs as a
/// child of the container docker.
fn instances_of(recipe: &RecipeFolder, host: &Host) -> Result<Vec<String>> {
    let name = recipe.name.as_str();
    let fixed = match name {
        "pelican" => vec!["pelican-panel".to_string(), "pelican-wings".to_string()],
        "matrix-hook" => vec!["synapse".to_string()],
        "domain" => vec![controller_name(host)?],
        _ => {
            return Ok(match default_name(&recipe.run_script) {
                Some(found) if runs_in_docker(&found, host)? => vec!["docker".to_string()],
                Some(found) => vec![found],
                None => Vec::new(),
            });
        }
    };
    Ok(fixed)
}

/// `sed -n 's/^\(ct\|app\)=\${RECIPE_NAME:-\([A-Za-z0-9._-]*\)}.*/\2/p' | head -n1`; None when no line matches or the name is empty.
fn default_name(script: &str) -> Option<String> {
    let found = script.split('\n').find_map(|line| {
        let rest = line
            .strip_prefix("ct=${RECIPE_NAME:-")
            .or_else(|| line.strip_prefix("app=${RECIPE_NAME:-"))?;
        let length = rest
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
            .count();
        rest.get(length..)?
            .starts_with('}')
            .then(|| rest.get(..length).unwrap_or("").to_string())
    })?;
    (!found.is_empty()).then_some(found)
}

/// The answers file of the instance says `RUNS=docker` on its last such line.
fn runs_in_docker(instance: &str, host: &Host) -> Result<bool> {
    let text = host
        .recipes()
        .state_text(&format!("recipe-{instance}.conf"))?;
    Ok(text.as_deref().and_then(|text| {
        text.split('\n')
            .rev()
            .find_map(|line| line.strip_prefix("RUNS="))
    }) == Some("docker"))
}

fn state_of(
    name: &str,
    instances: &[String],
    have: Option<&BTreeSet<String>>,
    host: &Host,
) -> Result<&'static str> {
    if name == "sunshine" {
        return Ok("parked");
    }
    let Some(have) = have else {
        return Ok("unknown");
    };
    if name == "matrix-hook" {
        return Ok(if host.recipes().state_exists("matrix-hook")? {
            "installed"
        } else {
            "not installed"
        });
    }
    let present = instances.iter().filter(|each| have.contains(*each)).count();
    Ok(if present == 0 {
        "not installed"
    } else if present == instances.len() {
        "installed"
    } else {
        "partly"
    })
}

mod asks;
mod steps;
#[cfg(test)]
mod tests;
mod versions;

pub(crate) use asks::RecipesAsks;
pub(crate) use steps::RecipesSteps;
pub(crate) use versions::RecipesVersions;

/// The operations of the app recipes.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation::read::<RecipesList>(),
        Operation::read::<RecipesVersions>(),
        Operation::read::<RecipesSteps>(),
        Operation::read::<RecipesAsks>(),
    ]
}

/// Which recipe to read, and the instance it would run as.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecipeInput {
    /// The name of the recipe.
    pub(crate) recipe: String,
    /// The instance it would run as; empty is as none.
    #[serde(default)]
    pub(crate) container: Option<String>,
}

/// The recipe the input names; a refusal with the words of the scripts when the names are no names or there is no such recipe.
fn recipe_of(input: &RecipeInput, host: &Host, verb: &str) -> Result<RecipeFolder> {
    let container = input.container.as_deref().filter(|name| !name.is_empty());
    if !is_name(&input.recipe) || container.is_some_and(|name| !is_name(name)) {
        return Err(Error::refused(format!(
            "usage: hs sys recipes {verb} <recipe> [<container>]"
        )));
    }
    host.recipes()
        .recipes()?
        .into_iter()
        .find(|recipe| recipe.name == input.recipe)
        .ok_or_else(|| Error::refused(format!("There is no recipe called '{}'.", input.recipe)))
}

/// `^[a-z0-9][a-z0-9-]{0,40}$`.
fn is_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && name.len() <= 41
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}
