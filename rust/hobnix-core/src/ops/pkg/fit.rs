//! `pkg fit`: whether an app that is not installed yet fits this server (`scripts/pkg-fit.sh`, `hs sys pkg fit`): what its package states
//! (the lines of `pkg cards`) next to the memory, the disk pool and the devices here, one line per package, repository and check: name, repo,
//! verdict, check, level, need, have, total. The lines are those of the script (tests/pkg-fit-rust.sh compares them). Read only.

use super::cards::PkgCards;
use super::market::{PkgMarket, tsv_row};
use crate::Result;
use crate::ops::parts::capability_is_on;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use std::collections::BTreeMap;

mod check;
mod server;

#[cfg(test)]
mod tests;

use check::{Stated, rows_of};

/// The operation `pkg fit`.
pub(crate) struct PkgFit;

/// The lines, each ended by a newline.
pub(crate) struct FitRows(String);

impl SysLines for FitRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// A package there is something to check for: an app that is not installed yet.
struct Open<'line> {
    name: &'line str,
    repository: &'line str,
    waits: bool,
}

/// The apps of the `pkg market` lines in state `new` or `waits`.
fn open_apps(market: &str) -> Vec<Open<'_>> {
    market
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next()?;
            let kind = fields.next()?;
            let repository = fields.next()?;
            let state = fields.nth(2)?;
            (kind == "recipe" && matches!(state, "new" | "waits")).then_some(Open {
                name,
                repository,
                waits: state == "waits",
            })
        })
        .collect()
}

/// What each card states, by name and repository; the first line of a pair counts.
fn stated(cards: &str) -> BTreeMap<(&str, &str), Stated<'_>> {
    let mut found = BTreeMap::new();
    for line in cards.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if let [name, repository, _, _, _, needs, ram_mb, disk_gb, gpu] = fields.as_slice() {
            found.entry((*name, *repository)).or_insert(Stated {
                needs,
                ram_mb,
                disk_gb,
                uses_gpu: *gpu == "yes",
            });
        }
    }
    found
}

impl Read for PkgFit {
    type Input = NoInput;
    type Output = FitRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg fit",
        summary: "Whether an app that is not installed yet fits this server",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &NoInput, host: &Host) -> Result<FitRows> {
        let market = PkgMarket::read(input, host)?.sys_lines();
        let open = open_apps(&market);
        if open.is_empty() {
            return Ok(FitRows(String::new()));
        }
        let cards = PkgCards::read(input, host)?.sys_lines();
        let cards = stated(&cards);
        let server = server::facts(host, capability_is_on("tailscale", host)?)?;
        let mut lines = String::new();
        for app in open {
            let package = cards.get(&(app.name, app.repository));
            let (verdict, rows) = rows_of(package, app.waits, &server);
            for row in rows {
                lines.push_str(&tsv_row(&[
                    app.name,
                    app.repository,
                    verdict,
                    &row.check,
                    row.level,
                    &row.need,
                    &row.have,
                    &row.total,
                ]));
            }
        }
        Ok(FitRows(lines))
    }
}
