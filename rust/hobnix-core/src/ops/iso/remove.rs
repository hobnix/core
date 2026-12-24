//! `iso remove`: deletes an image of the ISO library (`hs sys iso start remove <name> --confirm <name>`, the `start` of `remove` in
//! scripts/iso-change.sh). The name is typed again as the name of the thing that goes. The checks are those of the plan, in the order of the
//! script (a usable name, an image of that name, no instance that has it attached), then the typed name; nothing is deleted before all of
//! them held. Then the image and its checksum record are deleted (`rm -f -- DIR/NAME DIR/NAME.meta`): a link is removed and never followed,
//! and a name that is not one plain file name is refused by the adapter as well.
//!
//! It runs inline (ADR 0046 C5) with no lock, as the script has none. No fallback to the script follows a start of this change.

use super::plan::{IsoRefusal, check_removal};
use crate::Result;
use crate::ops::{
    AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration, Field,
    FieldKind, JobContext, Plan, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `iso remove`.
pub(crate) struct IsoRemove;

/// The words of a removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IsoRemoveInput {
    /// The name of the image.
    pub(crate) name: String,
    /// The name typed again; the removal does not start without it.
    #[serde(default)]
    pub(crate) confirm: Option<String>,
}

/// What the plan saw: the size of the image that goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoveFacts {
    /// The bytes of the file, as the library lists them.
    pub(crate) bytes: u64,
}

impl Change for IsoRemove {
    type Input = IsoRemoveInput;
    type Facts = RemoveFacts;
    const DECLARATION: Declaration = Declaration {
        name: "iso remove",
        summary: "Delete an image of the ISO library and its checksum record",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// Two file deletions. After an interruption a person looks at which of the two files are still in the library, then starts it again.
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Destructive,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 60 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "look which of the image and its .meta record are still in the library folder",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "The name of the image, ending in .iso",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "confirm",
            kind: FieldKind::Text,
            help: "The name typed again",
            is_required: true,
            is_positional: false,
        },
    ];

    fn targets(_input: &IsoRemoveInput) -> Vec<Target> {
        Vec::new()
    }

    fn plan(input: &IsoRemoveInput, host: &Host) -> Result<Plan<RemoveFacts>> {
        let name = input.name.as_str();
        let image = check_removal(name, host)?;
        if input.confirm.as_deref() != Some(name) {
            return Err(
                IsoRefusal::ConfirmMissing.refused(format!("type the name to confirm: {name}"))
            );
        }
        Ok(Plan {
            steps: vec![format!("delete {name} and its checksum record")],
            notes: Vec::new(),
            confirm: Some(name.to_string()),
            facts: RemoveFacts { bytes: image.bytes },
        })
    }

    fn apply(input: &IsoRemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step(&format!("delete {}", input.name), None)?;
        host.iso().remove_image(&input.name).map_err(|_cause| {
            IsoRefusal::DeleteFailed.refused(format!("{} could not be deleted.", input.name))
        })
    }
}

#[cfg(test)]
mod tests;
