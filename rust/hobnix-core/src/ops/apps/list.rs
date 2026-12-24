//! `apps list`: the recipe rows of `pkg states` with the declared health of each app laid over them (`--list` of `scripts/apps-list.sh`).
//! An app whose declared check fails while all its instances run is stage `on` with the flag `unhealthy`; an app without a check is as in
//! `pkg states`. A health check that cannot be read is no health at all, as in the script. Read only.

use super::health;
use crate::Result;
use crate::ops::pkg::states;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use std::collections::BTreeMap;

/// The operation `apps list`.
pub(crate) struct AppsList;

/// The lines, each ended by a newline.
pub(crate) struct AppRows(String);

impl SysLines for AppRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for AppsList {
    type Input = NoInput;
    type Output = AppRows;

    const DECLARATION: Declaration = Declaration {
        name: "apps list",
        summary: "The apps with their lifecycle stage",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<AppRows> {
        let words: BTreeMap<String, String> = health::rows(host)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(name, word)| (name.to_string(), word.to_string()))
            .collect();
        Ok(AppRows(states::rows(host, Some("recipe"), &words)))
    }
}
