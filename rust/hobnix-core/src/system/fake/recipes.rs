//! A fake of the app recipes: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::{RecipeFolder, Recipes};
use std::collections::BTreeMap;

/// The fake [`Recipes`].
#[derive(Debug, Clone, Default)]
pub struct FakeRecipes {
    /// The recipes, by name.
    pub recipes: Vec<RecipeFolder>,
    /// The files of the state folder, by name.
    pub state: BTreeMap<String, String>,
    /// The text of `packages/installed.toml`; None is no file.
    pub installed: Option<String>,
    /// Names that exist in the state folder without a text a test needs (a folder, say).
    pub existing: Vec<String>,
}

impl Recipes for FakeRecipes {
    fn recipes(&self) -> Result<Vec<RecipeFolder>, SystemError> {
        Ok(self.recipes.clone())
    }

    fn state_text(&self, file: &str) -> Result<Option<String>, SystemError> {
        Ok(self.state.get(file).cloned())
    }

    fn installed_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.installed.clone())
    }

    fn state_exists(&self, file: &str) -> Result<bool, SystemError> {
        Ok(self.state.contains_key(file) || self.existing.iter().any(|name| name == file))
    }
}
