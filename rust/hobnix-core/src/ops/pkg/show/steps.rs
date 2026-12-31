//! The fixed step words of the install job for a package (`steps` of `scripts/pkg_repo.py`); the job refuses to differ from what was shown.

use super::values::{is_truthy, table_of, words_of};
use crate::Result;
use toml::{Table, Value as Toml};

/// The `step TAB <name> TAB <text>` lines.
pub(super) fn steps(manifest: &Table) -> Result<Vec<Vec<String>>> {
    let needs = [
        words_of(manifest, "needs")?,
        words_of(manifest, "requires")?,
    ]
    .concat();
    let kind = manifest.get("kind").and_then(Toml::as_str);
    let mut all = vec![("read", "Fetch the verified release".to_string())];
    if !needs.is_empty() {
        all.push(("needs", format!("Meet what it needs: {}", needs.join(", "))));
    }
    if kind == Some("recipe") {
        if is_truthy(manifest.get("ask")) {
            all.push(("ask", "Ask the questions".to_string()));
        }
        all.push(("run", "Run the recipe".to_string()));
        if is_truthy(table_of(manifest, "app")?.get("health")) {
            all.push(("check", "Check that it answers".to_string()));
        }
        all.push(("done", "Show where to open it".to_string()));
    } else {
        all.push(("on", "Switch it on".to_string()));
        if kind == Some("capability") && is_truthy(manifest.get("module")) {
            all.push(("rebuild", "Rebuild the system".to_string()));
        }
        all.push(("check", "Check that it works".to_string()));
    }
    Ok(all
        .into_iter()
        .map(|(name, text)| vec!["step".to_string(), name.to_string(), text])
        .collect())
}
