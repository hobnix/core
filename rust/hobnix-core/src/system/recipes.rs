//! The app recipes of this machine as files (ADR 0036 SA1): the folders `packages/<name>/` that hold a `run.sh`, and the files the
//! recipes leave in the state folder. It is what `recipe_dirs`, `recipe_script` and `recipe_names` of scripts/lib/recipe-path.sh do.

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// The checkout on a server: the scripts run from a copy in the store that has no `packages/`, so this is the source then.
const SERVER_PACKAGES: &str = "/etc/nixos/packages";
/// The packages installed from a repository, under the state folder.
const INSTALLED: &str = "packages/current";

/// One recipe, as the files of its folder say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeFolder {
    /// The name of the folder.
    pub name: String,
    /// The text of its `run.sh`.
    pub run_script: String,
    /// The text of the `package.toml` beside it, when there is one.
    pub package_toml: Option<String>,
}

/// The recipes of this machine.
pub trait Recipes: fmt::Debug + Send + Sync {
    /// Read. Every recipe by name, sorted by bytes and without duplicates; where several folders have a recipe of one name the first
    /// folder counts, for its `run.sh` and its `package.toml`. A name that does not match `^[a-z0-9][a-z0-9-]{0,40}$` is left out.
    ///
    /// # Errors
    /// None today; the answer is what is there.
    fn recipes(&self) -> Result<Vec<RecipeFolder>, SystemError>;

    /// Read. The text of a file in the state folder (`recipe-<ct>.conf`); None when it is not there or cannot be read.
    ///
    /// # Errors
    /// None today.
    fn state_text(&self, file: &str) -> Result<Option<String>, SystemError>;

    /// Read. The text of `packages/installed.toml` in the state folder (what `hs pkg` knows about the installed packages); None when it
    /// is not there or cannot be read.
    ///
    /// # Errors
    /// None today.
    fn installed_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Whether a file or folder of the state folder exists (`[ -e ]`).
    ///
    /// # Errors
    /// None today.
    fn state_exists(&self, file: &str) -> Result<bool, SystemError>;
}

/// The [`Recipes`] of this machine.
#[derive(Debug)]
pub(crate) struct RecipeFiles {
    roots: Vec<PathBuf>,
    state: PathBuf,
}

impl RecipeFiles {
    pub(crate) fn new(config: &Config) -> RecipeFiles {
        RecipeFiles {
            roots: roots(config),
            state: config.state_folder().clone(),
        }
    }
}

/// The folders that hold recipes, as `recipe_dirs` gives them: `HS_RECIPES_DIR` alone, else the checkout, the server checkout and the
/// installed packages, each when it is a folder, without a folder twice.
fn roots(config: &Config) -> Vec<PathBuf> {
    if let Some(only) = config.filled("HS_RECIPES_DIR") {
        return vec![PathBuf::from(only)];
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    let checkout = super::parts::checkout_of(config);
    let candidates = [
        (!checkout.as_os_str().is_empty()).then(|| checkout.join("packages")),
        Some(PathBuf::from(SERVER_PACKAGES)),
        Some(config.state_folder().join(INSTALLED)),
    ];
    for candidate in candidates.into_iter().flatten() {
        let candidate = lexical(&candidate);
        if candidate.is_dir() && !roots.contains(&candidate) {
            roots.push(candidate);
        }
    }
    roots
}

/// The path without `.` and `..` words, as `cd` and `pwd` write it.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other @ (Component::Prefix(_) | Component::RootDir | Component::Normal(_)) => {
                out.push(other.as_os_str());
            }
        }
    }
    out
}

/// `^[a-z0-9][a-z0-9-]{0,40}$`.
fn is_recipe_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let first_ok = bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    first_ok
        && name.len() <= 41
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A state file is one name in the state folder.
fn is_plain_name(file: &str) -> bool {
    !file.is_empty() && !file.contains('/') && file != "." && file != ".."
}

impl Recipes for RecipeFiles {
    fn recipes(&self) -> Result<Vec<RecipeFolder>, SystemError> {
        let mut found: Vec<RecipeFolder> = Vec::new();
        for root in &self.roots {
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                if !is_recipe_name(&name) || found.iter().any(|recipe| recipe.name == name) {
                    continue;
                }
                let folder = root.join(&name);
                // `[ -f run.sh ]` follows a link
                if !folder
                    .join("run.sh")
                    .metadata()
                    .is_ok_and(|meta| meta.is_file())
                {
                    continue;
                }
                let Ok(script) = fs::read(folder.join("run.sh")) else {
                    continue;
                };
                found.push(RecipeFolder {
                    name,
                    run_script: String::from_utf8_lossy(&script).into_owned(),
                    package_toml: fs::read(folder.join("package.toml"))
                        .ok()
                        .map(|text| String::from_utf8_lossy(&text).into_owned()),
                });
            }
        }
        found.sort_by(|first, second| first.name.cmp(&second.name));
        Ok(found)
    }

    fn state_text(&self, file: &str) -> Result<Option<String>, SystemError> {
        if !is_plain_name(file) {
            return Ok(None);
        }
        Ok(fs::read(self.state.join(file))
            .ok()
            .map(|text| String::from_utf8_lossy(&text).into_owned()))
    }

    fn installed_text(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read(self.state.join("packages").join("installed.toml"))
            .ok()
            .map(|text| String::from_utf8_lossy(&text).into_owned()))
    }

    fn state_exists(&self, file: &str) -> Result<bool, SystemError> {
        Ok(is_plain_name(file) && self.state.join(file).exists())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipe_name_is_lower_case_words() {
        for good in ["a", "0day", "arr", "matrix-hook", &"a".repeat(41)] {
            assert!(is_recipe_name(good), "{good}");
        }
        for bad in ["", "-a", "A", "a_b", "a.b", &"a".repeat(42)] {
            assert!(!is_recipe_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_dots_of_a_path_are_folded_like_pwd_does() {
        assert_eq!(
            lexical(Path::new("/x/scripts/lib/../../packages")),
            PathBuf::from("/x/packages")
        );
    }

    #[test]
    fn the_first_folder_of_a_name_counts() {
        let dir = std::env::temp_dir().join(format!("hobnix-recipes-{}", std::process::id()));
        fs::remove_dir_all(&dir).unwrap_or_default();
        for (root, text) in [("one", "first"), ("two", "second")] {
            let folder = dir.join(root).join("arr");
            fs::create_dir_all(&folder).expect("folder");
            fs::write(folder.join("run.sh"), text).expect("run.sh");
        }
        fs::create_dir_all(dir.join("two/only-here")).expect("folder");
        fs::write(dir.join("two/only-here/run.sh"), "x").expect("run.sh");
        fs::create_dir_all(dir.join("two/no-script")).expect("folder");
        let files = RecipeFiles {
            roots: vec![dir.join("one"), dir.join("two")],
            state: dir.clone(),
        };
        let names: Vec<(String, String)> = files
            .recipes()
            .expect("recipes")
            .into_iter()
            .map(|recipe| (recipe.name, recipe.run_script))
            .collect();
        assert_eq!(
            names,
            vec![
                ("arr".to_string(), "first".to_string()),
                ("only-here".to_string(), "x".to_string())
            ]
        );
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
