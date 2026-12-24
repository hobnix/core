//! `hobnix recipes --list|--versions|steps|asks <recipe> [<container>]`: call the operation `recipes list`, `versions` or `steps` and write its
//! `hs sys recipes list|versions|steps` lines (the same lines as scripts/recipes-list.sh, recipes-versions.sh and recipe-steps.sh, which
//! the rows keep as their fallback).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix recipes --list|--versions|steps|asks <recipe> [<container>]";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let (name, input) = match args {
        [word] if word == "--list" => ("recipes list".to_string(), Value::Object(Map::new())),
        [word] if word == "--versions" => {
            ("recipes versions".to_string(), Value::Object(Map::new()))
        }
        [word, recipe] if word == "steps" || word == "asks" => {
            (format!("recipes {word}"), with_recipe(recipe, None))
        }
        [word, recipe, container] if word == "steps" || word == "asks" => (
            format!("recipes {word}"),
            with_recipe(recipe, Some(container)),
        ),
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(&name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

fn with_recipe(recipe: &str, container: Option<&String>) -> Value {
    let mut input = Map::new();
    input.insert("recipe".to_string(), Value::String(recipe.to_string()));
    if let Some(name) = container {
        input.insert("container".to_string(), Value::String(name.clone()));
    }
    Value::Object(input)
}
