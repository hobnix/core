//! `recipes steps`: the pages a recipe groups its questions into. The lines are those of scripts/recipe-steps.sh, byte for byte
//! (tests/recipes-steps-rust.sh compares them).

use super::{RecipeInput, recipe_of};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;

/// The operation `recipes steps`.
pub(crate) struct RecipesSteps;

/// The lines, each ended by a newline.
pub(crate) struct StepRows(String);

impl SysLines for StepRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

pub(super) const RECIPE_FIELDS: &[Field] = &[
    Field {
        name: "recipe",
        kind: FieldKind::Text,
        help: "The name of the recipe",
        is_required: true,
        is_positional: true,
    },
    Field {
        name: "container",
        kind: FieldKind::Text,
        help: "The instance it would run as, when not the recipe's own name",
        is_required: false,
        is_positional: true,
    },
];

impl Read for RecipesSteps {
    type Input = RecipeInput;
    type Output = StepRows;

    const DECLARATION: Declaration = Declaration {
        name: "recipes steps",
        summary: "The pages a recipe groups its questions into",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = RECIPE_FIELDS;

    fn targets(_input: &RecipeInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &RecipeInput, host: &Host) -> Result<StepRows> {
        let recipe = recipe_of(input, host, "steps")?;
        Ok(StepRows(rows(&recipe.run_script)))
    }
}

/// Each step in the order of its first `# step:` line: id, label, help, the keys asked in it; `-` for what is empty.
fn rows(script: &str) -> String {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut helps: Vec<(String, String)> = Vec::new();
    let mut keys: Vec<(String, Vec<String>)> = Vec::new();
    for line in script.split('\n') {
        if let Some(rest) = line.strip_prefix("# step: ") {
            let fields: Vec<&str> = rest.split('|').collect();
            let id = fields.first().copied().unwrap_or("");
            if is_step_id(id) && !order.iter().any(|(known, _)| known == id) {
                order.push((
                    id.to_string(),
                    cleaned(fields.get(1).copied().unwrap_or("")),
                ));
            }
        } else if let Some(rest) = line.strip_prefix("# help: ") {
            let fields: Vec<&str> = rest.split('|').collect();
            let id = fields.first().copied().unwrap_or("");
            if is_step_id(id) {
                let text = cleaned(&fields.get(1..).unwrap_or(&[]).join("|"));
                helps.retain(|(known, _)| known != id);
                helps.push((id.to_string(), text));
            }
        } else if let Some(rest) = line.strip_prefix("# ask: ") {
            // `KEY|label|kind|default|pattern|when|step`: the 7th field puts the question on a page
            let fields: Vec<&str> = rest.split('|').collect();
            let step = fields.get(6).copied().unwrap_or("");
            if fields.len() >= 7 && !step.is_empty() {
                let key = fields.first().copied().unwrap_or("").to_string();
                match keys.iter_mut().find(|(known, _)| known == step) {
                    Some((_, list)) => list.push(key),
                    None => keys.push((step.to_string(), vec![key])),
                }
            }
        }
    }
    let mut lines = String::new();
    for (id, label) in &order {
        let help = helps
            .iter()
            .find(|(known, _)| known == id)
            .map_or("", |(_, text)| text.as_str());
        let asked = keys
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, list)| list.join(","))
            .unwrap_or_default();
        let dash = |text: &str| {
            if text.is_empty() {
                "-".to_string()
            } else {
                text.to_string()
            }
        };
        lines.push_str(&[id.clone(), dash(label), dash(help), dash(&asked)].join("\t"));
        lines.push('\n');
    }
    lines
}

/// `^[a-z0-9][a-z0-9-]{0,40}$`.
fn is_step_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && id.len() <= 41
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A tab or a carriage return becomes a space.
fn cleaned(text: &str) -> String {
    text.replace(['\t', '\r'], " ")
}
