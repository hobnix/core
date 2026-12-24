//! `apps health`: the declared health of the apps that declare `[app.health]`: name, `healthy`, `unhealthy` or `stopped`. The lines are those
//! of `--health` of `scripts/apps-list.sh` (`scripts/app_health.py`), byte for byte (tests/apps-health-rust.sh compares them).
//!
//! The only address that is looked at is the one Incus reports for the first instance of the app itself; nothing in a manifest names a
//! host. A manifest's `host`, `url` or `address` is not read.

use crate::Result;
use crate::ops::recipes::RecipesList;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use toml::{Table, Value};

/// The operation `apps health`.
pub(crate) struct AppsHealth;

/// The lines, each ended by a newline.
pub(crate) struct HealthRows(String);

impl SysLines for HealthRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// How long a look may take when the manifest says nothing.
const DEFAULT_TIMEOUT_SECONDS: u64 = 5;

impl Read for AppsHealth {
    type Input = NoInput;
    type Output = HealthRows;

    const DECLARATION: Declaration = Declaration {
        name: "apps health",
        summary: "The declared health of the apps that declare a check",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<HealthRows> {
        Ok(HealthRows(rows(host)?))
    }
}

/// The health of every app, as `name<TAB>word` lines in the order of the manifests.
pub(crate) fn rows(host: &Host) -> Result<String> {
    let recipes = instances_of_recipes(host);
    let instances = host.incus().instances().unwrap_or_default();
    let running: BTreeMap<String, String> = instances
        .iter()
        .map(|instance| {
            let state = instance.status.clone().unwrap_or_default();
            (
                instance.name.trim().to_string(),
                state.trim().to_lowercase(),
            )
        })
        .collect();
    let address: BTreeMap<&str, &str> = instances
        .iter()
        .filter_map(|instance| Some((instance.name.as_str(), instance.ipv4.as_deref()?)))
        .collect();
    let mut seen = BTreeSet::new();
    let mut lines = String::new();
    for file in host.packages().manifests()? {
        let manifest: Table = file.text.parse().map_err(|error: toml::de::Error| {
            crate::Error::failed(format!("{} does not parse: {error}", file.path))
        })?;
        let name = manifest.get("name").and_then(Value::as_str).unwrap_or("");
        let declared = declared_health(&manifest);
        let (Some(declared), Some(cts)) = (declared, recipes.get(name)) else {
            continue;
        };
        if !seen.insert(name.to_string()) {
            continue;
        }
        let ours: Vec<&str> = cts
            .iter()
            .map(String::as_str)
            .filter(|instance| running.contains_key(*instance))
            .collect();
        let word = health_of(host, declared, &ours, &running, &address);
        lines.push_str(name);
        lines.push('\t');
        lines.push_str(word);
        lines.push('\n');
    }
    Ok(lines)
}

/// `[app.health]` of a recipe, when the manifest has one.
fn declared_health(manifest: &Table) -> Option<&Table> {
    if manifest.get("kind").and_then(Value::as_str) != Some("recipe") {
        return None;
    }
    manifest.get("app")?.as_table()?.get("health")?.as_table()
}

/// The instances each recipe sets up, by recipe name (`recipes list`, third field); none for a recipe without.
fn instances_of_recipes(host: &Host) -> BTreeMap<String, Vec<String>> {
    let text = RecipesList::read(&NoInput, host)
        .map(|rows| rows.sys_lines())
        .unwrap_or_default();
    text.split('\n')
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let fields: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let cts = fields.get(2).map_or("", |field| field.trim());
            let list = if cts.is_empty() || cts == "-" {
                Vec::new()
            } else {
                cts.split(',').map(str::to_string).collect()
            };
            Some((fields.first()?.to_string(), list))
        })
        .collect()
}

/// `health_of`: stopped unless every instance runs; then the check the app declares.
fn health_of(
    host: &Host,
    declared: &Table,
    instances: &[&str],
    running: &BTreeMap<String, String>,
    address: &BTreeMap<&str, &str>,
) -> &'static str {
    let first = instances.first().copied();
    let all_run = instances
        .iter()
        .all(|name| running.get(*name).is_some_and(|state| state == "running"));
    let Some(first) = first.filter(|_| all_run) else {
        return "stopped";
    };
    let check = declared
        .get("check")
        .and_then(Value::as_str)
        .unwrap_or("container");
    if check == "container" {
        return "healthy";
    }
    let Some(target) = address.get(first).copied().filter(|text| !text.is_empty()) else {
        return "unhealthy";
    };
    let Some(port) = declared
        .get("port")
        .and_then(Value::as_integer)
        .and_then(|number| u16::try_from(number).ok())
    else {
        return "unhealthy";
    };
    let seconds = declared
        .get("timeout")
        .and_then(Value::as_integer)
        .and_then(|number| u64::try_from(number).ok())
        .unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    let limit = Duration::from_secs(seconds);
    let path = declared.get("path").and_then(Value::as_str).unwrap_or("/");
    let answers = match check {
        "tcp" => host.probe().is_port_open(target, port, limit),
        "http" => host.probe().is_page_answering(target, port, path, limit),
        _ => false,
    };
    if answers { "healthy" } else { "unhealthy" }
}
