//! `notify remove` and `notify migrate`: what `hs sys notify start remove|migrate` (scripts/notify-change.sh, scripts/notify-channel.sh) does
//! with the channel files. Quick changes of small files that run in the process of their caller (ADR 0046 C5).
//!
//! There is no lock: the script takes none, and a byte-for-byte port keeps it so (decision of the orchestrator, ADR 0035). Two changes of the
//! channel files at the same moment can lose one; the lock is an item of 0.16 (#1775).

use crate::ops::{
    AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration, Field,
    FieldKind, JobContext, NoInput, Plan, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The quick change of a small file that runs in the process of its caller (ADR 0046 C5).
const FILE_CHANGE: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Inline,
    danger: Danger::Normal,
    cancel: CancelClass::Never,
    push_on_success: false,
    time_rule: TimeRule::Limit { seconds: 60 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};

/// What the plan found: the lines it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StartFacts {
    /// The heading of the plan.
    pub(crate) heading: String,
}

/// What `hs sys notify start` says when the files cannot be written.
const NOT_WRITTEN: &str = "The channel list could not be written.";

/// The operation `notify remove`.
pub(crate) struct NotifyRemove;

/// The channel to remove.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveInput {
    /// The name of the channel.
    pub(crate) name: String,
}

impl Change for NotifyRemove {
    type Input = RemoveInput;
    type Facts = StartFacts;
    const DECLARATION: Declaration = Declaration {
        name: "notify remove",
        summary: "Remove a notification channel",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = FILE_CHANGE;
    const FIELDS: &'static [Field] = &[Field {
        name: "name",
        kind: FieldKind::Text,
        help: "The name of the channel (hs notify channel list)",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &RemoveInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &RemoveInput) -> Option<String> {
        Some(format!("notify remove {}", input.name))
    }

    fn plan(input: &RemoveInput, _host: &Host) -> Result<Plan<StartFacts>> {
        Ok(Plan {
            steps: vec!["delete its settings, the secret with them".to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: StartFacts {
                heading: format!("remove the channel {}", input.name),
            },
        })
    }

    fn apply(input: &RemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let channels = host.notify_channels();
        job.step("write the channels as files", None)?;
        if !channels.migrate()? {
            return Err(Error::refused(NOT_WRITTEN));
        }
        job.step("delete the channel", None)?;
        if !channels.remove(&input.name)? {
            return Err(Error::refused("The channel could not be removed."));
        }
        Ok(())
    }
}

/// The operation `notify migrate`.
pub(crate) struct NotifyMigrate;

impl Change for NotifyMigrate {
    type Input = NoInput;
    type Facts = StartFacts;
    const DECLARATION: Declaration = Declaration {
        name: "notify migrate",
        summary: "Write the notification channels as files",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = FILE_CHANGE;
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &NoInput) -> Option<String> {
        Some("notify migrate".to_string())
    }

    fn plan(_input: &NoInput, _host: &Host) -> Result<Plan<StartFacts>> {
        Ok(Plan {
            steps: vec![
                "turn the channels derived from the old settings into files (nothing is lost)"
                    .to_string(),
            ],
            notes: Vec::new(),
            confirm: None,
            facts: StartFacts {
                heading: "write the channels as files".to_string(),
            },
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("write the channels as files", None)?;
        if host.notify_channels().migrate()? {
            Ok(())
        } else {
            Err(Error::refused(NOT_WRITTEN))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::{FakeKernel, FakeNotifyChannels, FakeScripts, FakeSystemd};

    struct Quiet;
    impl JobContext for Quiet {
        fn step(&mut self, _text: &str, _cancel: Option<CancelClass>) -> Result<()> {
            Ok(())
        }

        fn safe_point(&mut self) -> Result<()> {
            Ok(())
        }

        fn credential(&mut self, _name: crate::ops::CredentialName) -> Result<crate::Secret> {
            Err(Error::failed("no password"))
        }
    }

    fn host(channels: FakeNotifyChannels) -> (Host, crate::system::fake::Changes) {
        let changes = channels.changes.clone();
        (
            Host::with(
                Box::new(FakeSystemd::default()),
                Box::new(FakeKernel::default()),
                Box::new(FakeScripts::default()),
            )
            .with_notify_channels(Box::new(channels)),
            changes,
        )
    }

    #[test]
    fn a_remove_writes_the_files_first_and_then_deletes_the_channel() {
        let (host, changes) = host(FakeNotifyChannels::default());
        let input = RemoveInput {
            name: "lan".to_string(),
        };
        NotifyRemove::apply(&input, &mut Quiet, &host).expect("removed");
        assert_eq!(changes.calls(), ["migrate", "remove lan"]);
    }

    #[test]
    fn a_write_that_fails_is_refused_with_the_text_of_the_script() {
        let (host, changes) = host(FakeNotifyChannels {
            write_fails: true,
            ..FakeNotifyChannels::default()
        });
        let migrate = NotifyMigrate::apply(&NoInput, &mut Quiet, &host).expect_err("refused");
        assert_eq!(migrate.message(), "The channel list could not be written.");
        let input = RemoveInput {
            name: "lan".to_string(),
        };
        let remove = NotifyRemove::apply(&input, &mut Quiet, &host).expect_err("refused");
        assert_eq!(remove.message(), "The channel list could not be written.");
        // nothing is removed when the list cannot be written
        assert!(
            !changes
                .calls()
                .iter()
                .any(|call| call.starts_with("remove"))
        );
    }
}
