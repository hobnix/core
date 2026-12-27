//! The least role of every `hs sys` row (scripts/lib/sys-roles.tsv, web-serve.py `RoleTable`) and the areas a token may never use.

use super::role::Role;

/// Words a bearer token never gets, whatever its role (web-serve.py `TOKEN_DENIED`).
pub const TOKEN_DENIED: &[&str] = &[
    "secrets",
    "terminal",
    "token",
    "unlock",
    "users",
    "vault",
    "vmconsole",
];
/// Change areas a token may plan and start (#944): none gives access that outlives the token.
pub const TOKEN_CHANGE_ALLOWED: &[&str] = &[
    "apps",
    "backup",
    "ct",
    "docker",
    "docker-app",
    "docker-registry",
    "expiry",
    "health",
    "iso",
    "jobs",
    "notify",
    "recipes",
    "shares",
];
/// Change areas a token never plans or starts.
pub const TOKEN_CHANGE_DENIED: &[&str] = &[
    "admin",
    "blueprint",
    "config",
    "dc",
    "disk",
    "ext",
    "fm",
    "gateway",
    "incident",
    "migrate",
    "net",
    "node",
    "ops",
    "parts",
    "peers",
    "pkg",
    "pool",
    "preset",
    "release",
    "routes",
    "secrets",
    "setup",
    "ssh-key",
    "system",
    "testlab",
    "token",
    "users",
    "vps",
];

/// The rows of the table: the words (`<name>` = any word) and the role they need.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleTable {
    rows: Vec<(Vec<String>, Role)>,
}

impl RoleTable {
    /// Read the text of sys-roles.tsv: comment lines, short lines and lines without a role are left out. An empty table (an unreadable
    /// file) answers admin for everything, so a missing file locks a viewer out and never lets one in.
    pub fn parse(text: &str) -> RoleTable {
        let rows = text
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut cols = line.split('\t');
                let words = cols.next()?;
                let role = Role::parse(cols.next()?)?;
                Some((words.split_whitespace().map(str::to_owned).collect(), role))
            })
            .collect();
        RoleTable { rows }
    }

    /// The best matching row (most fixed words, then the longest) for the words after `hs sys`: its role and words; `None` = no row.
    pub fn best(&self, words: &[&str]) -> Option<(Role, &[String])> {
        let mut best: Option<(Role, &[String])> = None;
        let mut key = (-1i64, -1i64);
        for (row, role) in &self.rows {
            if row.len() > words.len() {
                continue;
            }
            let mut fixed = 0i64;
            let mut fits = true;
            for (want, word) in row.iter().zip(words) {
                if want.starts_with('<') && want.ends_with('>') {
                    continue;
                }
                if want != word {
                    fits = false;
                    break;
                }
                fixed += 1;
            }
            let this = (fixed, i64::try_from(row.len()).unwrap_or(i64::MAX));
            if fits && this > key {
                best = Some((*role, row.as_slice()));
                key = this;
            }
        }
        best
    }

    /// The role the words need: the best row's, admin when no row fits (ADR 0012 decision 2).
    pub fn need(&self, words: &[&str]) -> Role {
        self.best(words).map_or(Role::Admin, |(role, _)| role)
    }

    /// The role as web-serve.py `_allowed` asks it: for `ext <package> <verb> ...` the higher of the package entry's role and the core
    /// row's (viewer when no core row fits). `package_roles` are the roles of the package entries that match the call (no entry = admin).
    pub fn need_with_package(&self, words: &[&str], package_roles: &[Role]) -> Role {
        if words.first() != Some(&"ext") || words.len() <= 2 {
            return self.need(words);
        }
        let table = self.best(words).map_or(Role::Viewer, |(role, _)| role);
        let entry = package_roles.iter().copied().min().unwrap_or(Role::Admin);
        entry.max(table)
    }
}
