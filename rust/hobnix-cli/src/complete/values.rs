//! The lists behind `<share>`, `<pool>`, `<ct>`, `<user>`, `<group>`, `<disk>` and `<package>`: `values_of` and `cached` of scripts/lib/hs.sh.
//! A list is kept for 30 seconds in a file of `HS_COMPLETE_DIR`, the same file as the shell keeps, so both read each other's. A list that
//! cannot be found is an empty list, never an error: a completion without names is what the shell printed too.

use hobnix_core::capability::Capabilities;
use hobnix_core::system::{Config, Lookups, SystemError};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// How long a cached list is used.
const CACHE_LIFE: Duration = Duration::from_secs(30);

/// The text of a list: one name a line.
fn text(names: &[String]) -> String {
    names
        .iter()
        .flat_map(|name| [name.as_str(), "\n"])
        .collect()
}

/// What `cached <name> <command>` prints: the file when it is younger than 30 seconds, else what `produce` gives, which is kept for the
/// next call (a folder that cannot be made, or a file that cannot be written, does not stop the answer).
fn cached(folder: &Path, name: &str, produce: impl FnOnce() -> String) -> String {
    let file = folder.join(name);
    let fresh = std::fs::metadata(&file)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age < CACHE_LIFE);
    if fresh && let Ok(kept) = std::fs::read_to_string(&file) {
        return kept;
    }
    let made = produce();
    if std::fs::create_dir_all(folder).is_ok() {
        let temporary = folder.join(format!("{name}.tmp.{}", std::process::id()));
        if std::fs::write(&temporary, &made).is_ok() && std::fs::rename(&temporary, &file).is_err()
        {
            std::fs::remove_file(&temporary).unwrap_or_default();
        }
    }
    made
}

/// The names of a folder, as `ls` lists them: no name that starts with a dot, in name order.
fn entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map(|read| {
            read.filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| !name.starts_with('.') && !name.ends_with(':'))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn or_empty(result: Result<Vec<String>, SystemError>) -> Vec<String> {
    result.unwrap_or_default()
}

/// The list for a placeholder, as the shell prints it. `packages` are the names of every package (`<package>` is not cached).
pub(super) fn of(
    config: &Config,
    lookups: &dyn Lookups,
    packages: &[String],
    placeholder: &str,
) -> String {
    let folder = config.complete_dir();
    let domain = || Capabilities::from_config(config).is_on("ad");
    match placeholder {
        "<share>" => {
            let bulk = Path::new(config.setting("HS_BULK").unwrap_or("/bulk")).to_path_buf();
            let raw = cached(&folder, "shares", || {
                // `ls` sorts its folders too: sensitive comes before shares
                let mut names = entries(&bulk.join("sensitive"));
                names.extend(entries(&bulk.join("shares")));
                text(&names)
            });
            // `sort -u` is outside the cache
            let mut names: Vec<String> = raw
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            names.sort();
            names.dedup();
            text(&names)
        }
        "<pool>" => cached(&folder, "pools", || text(&or_empty(lookups.pools()))),
        "<ct>" => cached(&folder, "cts", || text(&or_empty(lookups.instance_names()))),
        "<user>" => cached(&folder, "users", || {
            text(&or_empty(lookups.users(domain())))
        }),
        "<group>" => cached(&folder, "groups", || {
            text(&or_empty(lookups.groups(domain())))
        }),
        "<disk>" => cached(&folder, "disks", || text(&or_empty(lookups.disk_ids()))),
        "<package>" => text(packages),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests;
