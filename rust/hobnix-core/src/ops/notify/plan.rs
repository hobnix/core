//! The plan of a change of a notification channel (`hs sys notify plan add|set|remove|test|migrate`, scripts/notify-change.sh): the checks of the
//! input against the fields of the provider, and the lines that say what the change would do. It only reads. The start follows in a later step
//! (it is the work of scripts/notify-channel.sh); until then the row of the start stays on the script.
//!
//! The secret is the first line of the input of the caller: it is checked against the pattern of its field, handed to the provider's own
//! `check` on the input of that program, and never printed, put in an argument or in the environment.

mod lines;
mod settings;
#[cfg(test)]
mod tests;

use crate::Secret;
use crate::system::Host;

/// What a change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyAction {
    /// A new channel.
    Add,
    /// Other settings of a channel.
    Set,
    /// Take a channel away.
    Remove,
    /// Send one message to it.
    Test,
    /// Write the channels derived from the old settings as files.
    Migrate,
}

impl NotifyAction {
    /// The word of the command.
    pub fn word(self) -> &'static str {
        match self {
            NotifyAction::Add => "add",
            NotifyAction::Set => "set",
            NotifyAction::Remove => "remove",
            NotifyAction::Test => "test",
            NotifyAction::Migrate => "migrate",
        }
    }
}

/// What the words and the input ask for, after the checks that need no read.
#[derive(Debug)]
pub struct NotifyRequest {
    /// The action.
    pub action: NotifyAction,
    /// The name of the channel; empty for `migrate`.
    pub name: String,
    /// `--provider`; empty when not given.
    pub provider: String,
    /// `--min-priority`; empty when not given.
    pub min_priority: String,
    /// `--quiet`; empty when not given.
    pub quiet: String,
    /// `--enabled`; empty when not given.
    pub enabled: String,
    /// `--categories`; empty when not given.
    pub categories: String,
    /// The `--set key=value` words, in order.
    pub sets: Vec<String>,
    /// The `--secret key` words.
    pub secrets: Vec<String>,
    /// The first line of the input, when a secret was named; None when there was none.
    pub secret: Option<Secret>,
}

/// Why a plan stops: a refusal with its code, or something that is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStop {
    /// `status refused`, the reason and the code of the catalogue.
    Refused {
        /// The code.
        code: &'static str,
        /// The reason.
        reason: String,
    },
    /// `status needs`: the label of what is missing.
    Needs(String),
}

pub(super) fn refuse(code: &'static str, reason: impl Into<String>) -> PlanStop {
    PlanStop::Refused {
        code,
        reason: reason.into(),
    }
}

/// The lines of a plan that is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyPlan {
    /// The heading.
    pub heading: String,
    /// The steps.
    pub steps: Vec<String>,
    /// The notes.
    pub notes: Vec<String>,
    /// The warning that a person must read before typing the name (remove).
    pub danger: Option<String>,
    /// The name the person types (remove).
    pub confirm_name: Option<String>,
    /// The command as it is shown: never the secret.
    pub command: String,
}

/// `^[a-z][a-z0-9-]{0,30}$`.
#[must_use]
pub fn is_channel_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 31
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

/// The refusal the checks of the options give, in the order of the script; None when they pass.
#[must_use]
pub fn check_options(request: &NotifyRequest) -> Option<PlanStop> {
    let takes_options = matches!(request.action, NotifyAction::Add | NotifyAction::Set);
    if !takes_options
        && (!request.sets.is_empty()
            || !request.secrets.is_empty()
            || !request.min_priority.is_empty()
            || !request.quiet.is_empty()
            || !request.enabled.is_empty()
            || !request.categories.is_empty()
            || !request.provider.is_empty())
    {
        return Some(refuse(
            "notify.options-misplaced",
            "this action takes no options",
        ));
    }
    if request.secrets.len() > 1 {
        return Some(refuse("notify.secret-many", "one secret at a time"));
    }
    if !["", "min", "low", "default", "high", "urgent"].contains(&request.min_priority.as_str()) {
        return Some(refuse(
            "notify.priority-invalid",
            "the minimum priority is min, low, default, high or urgent",
        ));
    }
    if !["", "respect", "ignore"].contains(&request.quiet.as_str()) {
        return Some(refuse(
            "notify.quiet-invalid",
            "the quiet rule is respect or ignore",
        ));
    }
    if !["", "yes", "no"].contains(&request.enabled.as_str()) {
        return Some(refuse("notify.enabled-invalid", "enabled is yes or no"));
    }
    let classes = ["alarm", "status", "heartbeat", "digest"];
    if !request.categories.is_empty()
        && !request
            .categories
            .split(',')
            .all(|class| classes.contains(&class))
    {
        return Some(refuse(
            "notify.classes-invalid",
            "the message classes are alarm, status, heartbeat and digest",
        ));
    }
    None
}

/// Plans the change: reads the channels and the provider and checks the input against them.
///
/// # Errors
/// What the adapters cannot read, as a refusal of the plan.
pub fn plan_notify(host: &Host, request: &NotifyRequest) -> Result<NotifyPlan, PlanStop> {
    let name = request.name.as_str();
    let channels = host.notify_channels();
    let existing = if request.action == NotifyAction::Migrate {
        None
    } else {
        channels.load(name).ok().flatten()
    };
    let mut provider = request.provider.clone();
    match request.action {
        NotifyAction::Add => {
            if provider.is_empty() {
                return Err(PlanStop::Needs("provider".to_string()));
            }
            if existing.is_some() {
                return Err(refuse(
                    "notify.exists",
                    format!("There is already a channel called {name}."),
                ));
            }
        }
        NotifyAction::Set | NotifyAction::Remove | NotifyAction::Test => match &existing {
            Some(channel) => provider.clone_from(&channel.provider),
            None => {
                return Err(refuse(
                    "notify.unknown",
                    format!("There is no channel called {name}."),
                ));
            }
        },
        NotifyAction::Migrate => {}
    }
    if matches!(request.action, NotifyAction::Add | NotifyAction::Set) {
        settings::check(host, request, &provider)?;
    }
    Ok(lines::of(request, &provider))
}
