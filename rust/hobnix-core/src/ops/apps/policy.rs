//! `apps policy`: the update policy of an installed app, `notify` or `pinned`, read from its record `apps/<instance>.toml`, else the default its
//! package declares (`[app.update] default`), else `notify`. The answer is that of `policy <instance>` of scripts/app_version.py
//! (tests/apps-policy-rust.sh compares them). The write (`policy <instance> <value>`) stays in the script: the core declares no change that
//! a viewer may call (OP3), and the row lets a viewer write today.

mod text;

use crate::ops::recipes::RecipesList;
use crate::ops::{Caller, Declaration, Field, FieldKind, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::system::app_records::is_instance;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use text::{POLICIES, recorded_policy};

/// The operation `apps policy`.
pub(crate) struct AppsPolicy;

/// Which app.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyInput {
    /// The instance of the app.
    pub(crate) instance: String,
}

/// The line, ended by a newline.
pub(crate) struct PolicyRow(String);

impl SysLines for PolicyRow {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

const USAGE: &str = "usage: hs sys apps policy <instance> [notify|pinned]";

const INSTANCE_FIELD: Field = Field {
    name: "instance",
    kind: FieldKind::Text,
    help: "The instance of the app",
    is_required: true,
    is_positional: true,
};

/// The checks both the read and the write start with, in the order of the script: the name, Docker, and that the app is known (it has a record
/// or Incus has an instance of that name).
fn check_known(instance: &str, host: &Host) -> Result<()> {
    if !is_instance(instance) {
        return Err(Error::refused(USAGE));
    }
    if instance == "docker" {
        return Err(Error::refused(
            "apps that run inside Docker have no update policy yet",
        ));
    }
    let listed = host.incus().instances().unwrap_or_default();
    let is_known =
        host.app_records().has_record(instance)? || listed.iter().any(|item| item.name == instance);
    if is_known {
        Ok(())
    } else {
        Err(Error::refused(format!("no such app: {instance}")))
    }
}

/// The recipe whose instance this is: the first recipe that is installed (or partly) and has an instance of that name; empty when none has.
fn owner_of(instance: &str, host: &Host) -> String {
    let rows = RecipesList::read(&NoInput, host)
        .map(|rows| rows.sys_lines())
        .unwrap_or_default();
    let have = host.incus().instances().ok();
    for line in rows.split('\n') {
        let fields: Vec<&str> = line.split('\t').collect();
        let (Some(name), Some(cts), Some(state)) = (fields.first(), fields.get(2), fields.get(3))
        else {
            continue;
        };
        if fields.len() < 4 || !matches!(*state, "installed" | "partly") || matches!(*cts, "-" | "")
        {
            continue;
        }
        let present = |ct: &str| {
            have.as_ref()
                .is_none_or(|all| all.iter().any(|item| item.name == ct))
        };
        if cts
            .split(',')
            .any(|ct| ct == instance && ct != "docker" && present(ct))
        {
            return (*name).to_string();
        }
    }
    String::new()
}

/// `[app.update] default` of the package of `owner`, when it is a policy; else `notify`.
fn default_of(owner: &str, host: &Host) -> &'static str {
    let manifest = host
        .recipes()
        .recipes()
        .unwrap_or_default()
        .into_iter()
        .find(|recipe| recipe.name == owner)
        .and_then(|recipe| recipe.package_toml)
        .and_then(|text| text.parse::<toml::Table>().ok());
    let declared = manifest.as_ref().and_then(|table| {
        table
            .get("app")?
            .as_table()?
            .get("update")?
            .as_table()?
            .get("default")?
            .as_str()
    });
    POLICIES
        .iter()
        .copied()
        .find(|policy| Some(*policy) == declared)
        .unwrap_or("notify")
}

impl Read for AppsPolicy {
    type Input = PolicyInput;
    type Output = PolicyRow;

    const DECLARATION: Declaration = Declaration {
        name: "apps policy",
        summary: "The update policy of an installed app",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[INSTANCE_FIELD];

    fn targets(_input: &PolicyInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &PolicyInput, host: &Host) -> Result<PolicyRow> {
        check_known(&input.instance, host)?;
        let default = default_of(&owner_of(&input.instance, host), host);
        let record = host.app_records().record_text(&input.instance)?;
        let word = record
            .as_deref()
            .and_then(|text| recorded_policy(text, default))
            .unwrap_or(default);
        Ok(PolicyRow(format!("{word}\n")))
    }
}
