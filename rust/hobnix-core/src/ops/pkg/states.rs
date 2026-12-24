//! `pkg states`: the lifecycle stage of every package (ADR 0027): name, kind, stage (`available`, `installed`, `on`, `running`), flags, repository,
//! available version, installed version, instances and title. It is one merge of what `pkg market`, `parts list`, `parts pending`,
//! `recipes list` and the instances of Incus say (`states` of `scripts/pkg_states.py`, which `pkg.sh --states` feeds). An input that fails is
//! an empty one: the stage then comes from what is left. The lines are those of the script, byte for byte (tests/pkg-states-rust.sh compares
//! them). Read only.

use super::market::PkgMarket;
use crate::Result;
use crate::ops::parts::PartsPending;
use crate::ops::recipes::RecipesList;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

/// The operation `pkg states`.
pub(crate) struct PkgStates;

/// The lines, each ended by a newline.
pub(crate) struct StateRows(String);

impl SysLines for StateRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The flags in the order they are written.
const FLAGS: [&str; 7] = [
    "update",
    "waits",
    "orphan",
    "pending",
    "failed",
    "unhealthy",
    "stopped",
];

type Row = Vec<String>;

/// `rows()`: the tab separated lines of a text, keyed by their first field (a later line wins), empty lines left out.
fn keyed(text: &str) -> BTreeMap<String, Row> {
    text.split('\n')
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.trim_end_matches('\r')
                .split('\t')
                .map(str::to_string)
                .collect::<Row>()
        })
        .filter_map(|row| Some((row.first()?.clone(), row)))
        .collect()
}

/// `col(r, i)`: the field without white space, `-` when it is not there or empty.
fn col(row: Option<&Row>, index: usize) -> String {
    let field = row
        .and_then(|row| row.get(index))
        .map_or("", |field| field.trim());
    if field.is_empty() { "-" } else { field }.to_string()
}

/// What the five inputs say about one package.
struct Facts<'inputs> {
    market: Option<&'inputs Row>,
    part: Option<&'inputs Row>,
    recipe: Option<&'inputs Row>,
    pending: bool,
}

impl Facts<'_> {
    fn kind(&self) -> String {
        let kind = if self.market.is_some() {
            col(self.market, 1)
        } else {
            "?".to_string()
        };
        if kind != "?" {
            kind
        } else if self.recipe.is_some() {
            "recipe".to_string()
        } else if self.part.is_some() {
            if col(self.part, 2) == "extension" {
                "extension"
            } else {
                "capability"
            }
            .to_string()
        } else {
            kind
        }
    }
}

/// The stage and the flags of a package that is not a recipe.
fn part_stage(
    facts: &Facts<'_>,
    has_copy: bool,
    flags: &mut BTreeSet<&'static str>,
) -> &'static str {
    let stage = if facts.part.is_some() {
        if col(facts.part, 1) == "on" {
            if facts.pending { "on" } else { "running" }
        } else {
            "installed"
        }
    } else if has_copy {
        "installed"
    } else {
        "available"
    };
    if facts.pending {
        flags.insert("pending");
    }
    stage
}

/// The stage, the flags and the instances of a recipe.
fn recipe_stage(
    facts: &Facts<'_>,
    has_copy: bool,
    running: &BTreeMap<String, String>,
    unhealthy: bool,
    flags: &mut BTreeSet<&'static str>,
) -> (&'static str, Vec<String>) {
    let containers: Vec<String> = if facts.recipe.is_none() || col(facts.recipe, 2) == "-" {
        Vec::new()
    } else {
        col(facts.recipe, 2)
            .split(',')
            .map(str::to_string)
            .collect()
    };
    let recorded = if facts.recipe.is_some() {
        col(facts.recipe, 3)
    } else {
        "-".to_string()
    };
    let mut is_on = matches!(recorded.as_str(), "installed" | "partly");
    let mut instances = Vec::new();
    if !running.is_empty() {
        instances = containers
            .into_iter()
            .filter(|name| running.contains_key(name))
            .collect();
        is_on = is_on || !instances.is_empty();
    } else if recorded == "installed" {
        instances = containers;
    }
    if !is_on {
        let level = if has_copy || (facts.recipe.is_some() && facts.market.is_none()) {
            "installed"
        } else {
            "available"
        };
        return (level, instances);
    }
    let all_run = instances
        .iter()
        .all(|name| running.get(name).is_some_and(|now| now == "running"));
    if running.is_empty() || instances.is_empty() {
        return ("on", instances);
    }
    if all_run {
        // a declared check that fails: the instance runs but the app is not up (ADR 0027: running needs the check to pass)
        if unhealthy {
            flags.insert("unhealthy");
            return ("on", instances);
        }
        return ("running", instances);
    }
    flags.insert("stopped");
    ("on", instances)
}

/// The title: the market's, else the part's, else the recipe's description.
fn title_of(facts: &Facts<'_>) -> String {
    let from_market = if facts.market.is_some() {
        col(facts.market, 8)
    } else {
        "-".to_string()
    };
    if from_market != "-" {
        return from_market;
    }
    if facts.part.is_some() {
        col(facts.part, 5)
    } else if facts.recipe.is_some() {
        col(facts.recipe, 1)
    } else {
        "-".to_string()
    }
}

/// The row of one package.
fn row_of(
    name: &str,
    facts: &Facts<'_>,
    running: &BTreeMap<String, String>,
    unhealthy: bool,
) -> String {
    let market_state = if facts.market.is_some() {
        col(facts.market, 5)
    } else {
        "-".to_string()
    };
    let has_copy = facts.market.is_some() && col(facts.market, 4) != "-";
    let mut flags = BTreeSet::new();
    if let Some(flag) = ["update", "waits", "orphan"]
        .iter()
        .find(|flag| **flag == market_state)
    {
        flags.insert(*flag);
    }
    let kind = facts.kind();
    let (stage, instances) = if kind == "recipe" {
        recipe_stage(facts, has_copy, running, unhealthy, &mut flags)
    } else {
        (part_stage(facts, has_copy, &mut flags), Vec::new())
    };
    let listed: Vec<&str> = FLAGS
        .iter()
        .filter(|flag| flags.contains(*flag))
        .copied()
        .collect();
    let or_dash = |text: String| {
        if text.is_empty() {
            "-".to_string()
        } else {
            text
        }
    };
    let from_market = |index: usize| {
        if facts.market.is_some() {
            col(facts.market, index)
        } else {
            "-".to_string()
        }
    };
    let fields = [
        name.to_string(),
        kind,
        stage.to_string(),
        or_dash(listed.join(",")),
        from_market(2),
        from_market(3),
        from_market(4),
        or_dash(instances.join(",")),
        title_of(facts).replace('\t', " "),
    ];
    fields.join("\t") + "\n"
}

/// `incus list -f csv -c ns`: the state of each instance in lower case; none when Incus does not answer.
fn running(host: &Host) -> BTreeMap<String, String> {
    host.incus()
        .instances()
        .unwrap_or_default()
        .into_iter()
        .map(|instance| {
            let state = instance.status.unwrap_or_default().trim().to_lowercase();
            (instance.name.trim().to_string(), state)
        })
        .collect()
}

/// The lines of an operation that failed are none.
fn lines_of<Output: SysLines>(answer: Result<Output>) -> String {
    answer.map(|rows| rows.sys_lines()).unwrap_or_default()
}

impl Read for PkgStates {
    type Input = NoInput;
    type Output = StateRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg states",
        summary: "The lifecycle stage of every package",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<StateRows> {
        Ok(StateRows(rows(host, None, &BTreeMap::new())))
    }
}

/// The lines of every package, or of one kind of them; `health` maps an app to `unhealthy` when its declared check fails.
pub(crate) fn rows(host: &Host, kind: Option<&str>, health: &BTreeMap<String, String>) -> String {
    let market = keyed(&lines_of(PkgMarket::read(&NoInput, host)));
    let parts = keyed(&lines_of(crate::ops::parts::PartsList::read(
        &NoInput, host,
    )));
    let pending = keyed(&lines_of(PartsPending::read(&NoInput, host)));
    let recipes = keyed(&lines_of(RecipesList::read(&NoInput, host)));
    let running = running(host);
    let names: BTreeSet<&String> = market
        .keys()
        .chain(parts.keys())
        .chain(recipes.keys())
        .collect();
    let mut lines = String::new();
    for name in names {
        let facts = Facts {
            market: market.get(name),
            part: parts.get(name),
            recipe: recipes.get(name),
            pending: pending.contains_key(name),
        };
        if kind.is_some_and(|wanted| facts.kind() != wanted) {
            continue;
        }
        let unhealthy = health.get(name).is_some_and(|word| word == "unhealthy");
        lines.push_str(&row_of(name, &facts, &running, unhealthy));
    }
    lines
}
