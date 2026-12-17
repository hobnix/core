//! The small files `config set` and `config sync` read beside machine.toml: the example, the name of the admin account, the site name and the zones.

use std::fs;
use std::path::{Path, PathBuf};

/// `machine_example` of scripts/lib/machine.sh: the example of the setup (`explicit`, else that of the checkout, else the one beside
/// machine.toml when no folder was named), or the one the installed packages extend when that starts with it (`cmp -s -n`).
pub(super) fn example_text(
    files: &(Option<PathBuf>, Option<PathBuf>, PathBuf),
    generated: &Path,
) -> Option<String> {
    let (explicit, in_checkout, beside) = files;
    let mut chosen = explicit.clone().or_else(|| in_checkout.clone());
    let is_there = chosen.as_ref().is_some_and(|path| path.is_file());
    if !is_there && explicit.is_none() {
        chosen = Some(beside.clone());
    }
    let core_file = chosen.filter(|path| path.is_file())?;
    let core_bytes = fs::read(core_file).ok();
    let extended = fs::read(generated.join("machine.toml.example")).ok();
    let bytes = match (&core_bytes, extended) {
        (Some(core), Some(extended)) if extended.starts_with(core) => Some(extended),
        _ => core_bytes,
    };
    bytes.and_then(|bytes| String::from_utf8(bytes).ok())
}

/// `admin_user` of scripts/lib/admin.sh: the first line of the file, `adminuser` when it is missing or empty.
pub(super) fn admin_user(file: &Path) -> String {
    let first = fs::read_to_string(file)
        .ok()
        .and_then(|text| text.split('\n').next().map(str::to_string))
        .unwrap_or_default();
    if first.is_empty() {
        "adminuser".to_string()
    } else {
        first
    }
}

/// `cat` of the file Nix writes `siteName` to: without the line ends at its end.
pub(super) fn site_name_text(file: &Path) -> Option<String> {
    fs::read_to_string(file)
        .ok()
        .map(|text| text.trim_end_matches('\n').to_string())
}

/// Whether `name` is a file of the zone folder: the first folder that is one, else the last of the places
/// (`for zi in a b c; do [ -d "$zi" ] && break; done`).
pub(super) fn time_zone_exists(folders: &[PathBuf], name: &str) -> bool {
    if name.starts_with('/') || name.contains("..") {
        return false;
    }
    let folder = folders
        .iter()
        .find(|folder| folder.is_dir())
        .or_else(|| folders.last());
    folder.is_some_and(|folder| folder.join(name).is_file())
}
