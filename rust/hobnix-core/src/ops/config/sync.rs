//! `config sync`: puts machine.toml in the layout of `machine.toml.example` (`hs sys config plan|start sync`, scripts/config-change.sh and
//! `machine-toml.py sync`): new options appear in their place, commented out, the values of the user stay, the paragraphs are the example's.
//! The plan lists the new options and is refused when there are none. The old file is kept as `machine.toml.before-sync`.

use super::layout::{Change as LayoutChange, sync};
use super::refusal::{ConfigRefusal, refuse};
use crate::Result;
use crate::locks::ConfigFile;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, JobContext, NoInput, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `config sync`.
pub(crate) struct ConfigSync;

/// What the plan saw: the options the example has and the file has not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SyncFacts {
    /// The new options and what each is, in the order of the example.
    pub(crate) new: Vec<NewOption>,
}

/// One new option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewOption {
    /// The name of the option.
    pub(crate) key: String,
    /// What it is, the first line of prose of its paragraph.
    pub(crate) description: String,
}

const NOTE: &str = "The new options appear commented out, nothing changes until you switch one on. Your values stay; a copy of the old file is kept.";

/// The new options of the file against the example; a refusal when there are none or when they cannot be told.
fn news(host: &Host) -> Result<(Vec<NewOption>, String, String)> {
    let machine = host.machine();
    let Some(file) = machine.current_text()? else {
        return Err(refuse(
            ConfigRefusal::NoMachineToml,
            "There is no machine.toml on this server.",
        ));
    };
    let nothing = || {
        refuse(
            ConfigRefusal::NothingNew,
            "Nothing is new: machine.toml is in the layout of the example already.",
        )
    };
    // `machine-sync.sh --list` fails quietly on an example that is not there or a file that does not parse: then nothing is new
    let Some(example) = machine.example_text()? else {
        return Err(nothing());
    };
    let synced = sync(&example, Some(&file)).map_err(|_error| nothing())?;
    if synced.new.is_empty() {
        return Err(nothing());
    }
    let new = synced
        .new
        .into_iter()
        .map(|(key, description)| NewOption { key, description })
        .collect();
    Ok((new, example, file))
}

impl Change for ConfigSync {
    type Input = NoInput;
    type Facts = SyncFacts;
    const DECLARATION: Declaration = Declaration {
        name: "config sync",
        summary: "Put machine.toml in the layout of the example",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// A quick change of machine.toml; the old file is kept, and starting it again does no harm.
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 60 },
        after_interrupt: AfterInterrupt::SafeToRepeat,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Config(ConfigFile::MachineToml),
            access: Access::Changes,
        }]
    }

    fn plan(_input: &NoInput, host: &Host) -> Result<Plan<SyncFacts>> {
        let (new, _, _) = news(host)?;
        Ok(Plan {
            steps: new
                .iter()
                .map(|option| format!("new option {}: {}", option.key, option.description))
                .collect(),
            notes: vec![NOTE.to_string()],
            confirm: None,
            facts: SyncFacts { new },
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let (_, example, file) = news(host)?;
        let failed = || {
            refuse(
                ConfigRefusal::RewriteFailed,
                "machine.toml could not be rewritten (it is left as it was)",
            )
        };
        job.step("write machine.toml in the layout of the example", None)?;
        let synced = sync(&example, Some(&file)).map_err(|_error| failed())?;
        if synced.result == LayoutChange::Changed {
            host.machine()
                .replace_file("sync", &synced.text)
                .map_err(|_error| failed())?;
        }
        Ok(())
    }
}
