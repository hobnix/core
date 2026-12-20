//! The operations on the SSH keys that may log in as the administrator (`sshKeys` in `machine.toml`).

mod add;
mod list;
mod refusal;
mod remove;
#[cfg(test)]
mod tests;

pub(crate) use add::SshKeyAdd;
pub(crate) use list::SshKeyList;
pub use refusal::KeyRefusal;
pub(crate) use remove::SshKeyRemove;

use crate::locks::ConfigFile;
use crate::ops::{
    Access, AfterInterrupt, CancelClass, ChangeDeclaration, Danger, Resource, RunMode, Target,
    TimeRule,
};

/// The second note of both plans.
const ONLY_MACHINE_TOML: &str = "This only changes machine.toml.";

/// The key of machine.toml the list is in, and the tag of the copy `machine.toml.before-ssh-key`.
const SSH_KEYS: &str = "sshKeys";
const TAG: &str = "ssh-key";

/// The list as the shell writes it to `machine_set` (`write_keys` of scripts/ssh-key.sh): `["a", "b"]`; a key has no quote or
/// backslash, which the shape of a key line makes sure of.
fn toml_list(keys: &[String]) -> String {
    let quoted: Vec<String> = keys.iter().map(|key| format!("\"{key}\"")).collect();
    format!("[{}]", quoted.join(", "))
}

/// The file both changes write, held by whoever writes it (ADR 0046 C2).
fn changes_machine_file() -> Vec<Target> {
    vec![Target {
        resource: Resource::Config(ConfigFile::MachineToml),
        access: Access::Changes,
    }]
}

/// The change half of both: a quick change of machine.toml that runs in the process of its caller (ADR 0046 C5), as the script
/// answered at once. A cut-off write left the file whole (one rename), so a person may start it again.
const KEYS_CHANGE: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Inline,
    danger: Danger::Normal,
    cancel: CancelClass::Never,
    push_on_success: false,
    time_rule: TimeRule::Limit { seconds: 60 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};
