//! `admin plan`: what a test push message, pinning the MACs, moving the upload cache or cleaning the fans would do, the read of
//! `hs sys admin plan <action>` (scripts/admin-change.sh `plan`): `status ok`, the lines of the plan, `long yes|no`. A refusal is an error
//! that carries its code (scripts/lib/error-codes.tsv) as its cause.

use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

#[cfg(test)]
mod tests;

/// The operation `admin plan`.
pub(crate) struct AdminPlan;

/// What the plan is asked for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdminPlanInput {
    /// `test-push`, `pin-macs`, `cache-mover` or `fans-clean`.
    pub(crate) action: String,
    /// How long the fans run, as it was typed; only for `fans-clean`, 8 when it is not given.
    #[serde(default)]
    pub(crate) seconds: Option<String>,
}

/// The lines of the answer.
pub(crate) struct PlanLines(Vec<String>);

impl SysLines for PlanLines {
    fn sys_lines(&self) -> String {
        self.0
            .iter()
            .flat_map(|line| [line.as_str(), "\n"])
            .collect()
    }
}

/// A refusal that has a code of its own in scripts/lib/error-codes.tsv; the front end reads it from the cause of the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminRefusal {
    /// No push address is set (`admin.no-push-address`).
    NoPushAddress,
    /// The storage is not a snapraid layout (`admin.not-snapraid`).
    NotSnapraid,
    /// Nothing is mounted as the upload cache (`admin.no-cache`).
    NoCache,
    /// The seconds are no number from 3 to 30 (`admin.seconds-invalid`).
    SecondsInvalid,
    /// No fan controller is found (`admin.no-fan-controller`).
    NoFanController,
}

impl AdminRefusal {
    /// The code of the refusal.
    pub fn code(self) -> &'static str {
        match self {
            AdminRefusal::NoPushAddress => "admin.no-push-address",
            AdminRefusal::NotSnapraid => "admin.not-snapraid",
            AdminRefusal::NoCache => "admin.no-cache",
            AdminRefusal::SecondsInvalid => "admin.seconds-invalid",
            AdminRefusal::NoFanController => "admin.no-fan-controller",
        }
    }

    fn reason(self) -> &'static str {
        match self {
            AdminRefusal::NoPushAddress => {
                "There is no push address yet: set one first (hs config set notifyUrl https://ntfy.sh/<a random topic>)."
            }
            AdminRefusal::NotSnapraid => {
                "There is no upload cache: it exists only on the snapraid layout."
            }
            AdminRefusal::NoCache => {
                "There is no upload cache on this server (nothing mounted at /mnt/bulk/cache)."
            }
            AdminRefusal::SecondsInvalid => "seconds must be a number between 3 and 30",
            AdminRefusal::NoFanController => {
                "No fan controller found (is the nct6775 driver loaded? see the Hardware page)."
            }
        }
    }

    fn refused(self) -> Error {
        Error::refused(self.reason()).because(self)
    }
}

impl fmt::Display for AdminRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for AdminRefusal {}

impl Read for AdminPlan {
    type Input = AdminPlanInput;
    type Output = PlanLines;

    const DECLARATION: Declaration = Declaration {
        name: "admin plan",
        summary: "What an admin chore would do",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "test-push, pin-macs, cache-mover or fans-clean",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "seconds",
            kind: FieldKind::Text,
            help: "How long the fans run, 3 to 30; only for fans-clean",
            is_required: false,
            is_positional: false,
        },
    ];

    /// None: the plan only reads.
    fn targets(_input: &AdminPlanInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &AdminPlanInput, host: &Host) -> Result<PlanLines> {
        let lines: &[&str] = match input.action.as_str() {
            "test-push" => test_push(host)?,
            "pin-macs" => PIN_MACS,
            "cache-mover" => cache_mover(host)?,
            "fans-clean" => return fans_clean(input.seconds.as_deref().unwrap_or("8"), host),
            other => {
                return Err(Error::refused(format!("unknown action {other}")));
            }
        };
        Ok(PlanLines(lines.iter().map(ToString::to_string).collect()))
    }
}

const PIN_MACS: &[&str] = &[
    "status\tok",
    "heading\tpin the MAC address of every instance",
    "step\twrite the MAC an instance has now as its own, so it keeps it (and its fixed address at the router)",
    "note\tHarmless and safe to repeat; the nightly job does the same for new instances.",
    "command\ths mac",
    "long\tno",
];

fn test_push(host: &Host) -> Result<&'static [&'static str]> {
    if !host.admin().has_push_address() {
        return Err(AdminRefusal::NoPushAddress.refused());
    }
    Ok(&[
        "status\tok",
        "heading\tsend a test push message",
        "step\tsend \"test\" to the push address of this server; it also goes to the journal",
        "note\tIf nothing arrives on your phone, the address or the app is wrong; the health check would not reach you either.",
        "command\ths health test",
        "long\tno",
    ])
}

fn cache_mover(host: &Host) -> Result<&'static [&'static str]> {
    if host.admin().bulk_type() != "snapraid" {
        return Err(AdminRefusal::NotSnapraid.refused());
    }
    if !host.admin().is_cache_mounted() {
        return Err(AdminRefusal::NoCache.refused());
    }
    Ok(&[
        "status\tok",
        "heading\tmove the upload cache to the data disks now",
        "step\tmove the files of the SSD cache to the data disks, also those changed in the last minutes (not open ones)",
        "step\tthen update the parity",
        "note\tIt runs before every parity sync anyway; do it by hand to empty a filling cache. Refused while a sync or a pool change holds the lock.",
        "command\ths cache-mover --now",
        "long\tyes",
    ])
}

/// `[[ $secs =~ ^[0-9]{1,2}$ ]] && [ $secs -ge 3 ] && [ $secs -le 30 ]`.
fn is_good_seconds(text: &str) -> bool {
    (1..=2).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text
            .parse::<u8>()
            .is_ok_and(|seconds| (3..=30).contains(&seconds))
}

fn fans_clean(seconds: &str, host: &Host) -> Result<PlanLines> {
    if !is_good_seconds(seconds) {
        return Err(AdminRefusal::SecondsInvalid.refused());
    }
    if !host.admin().has_fan_controller() {
        return Err(AdminRefusal::NoFanController.refused());
    }
    Ok(PlanLines(vec![
        "status\tok".to_string(),
        format!("heading\trun the fans at full speed for {seconds} seconds"),
        format!("step\tset every fan to 100 % for {seconds} seconds, then back exactly as it was"),
        "warn\tThe fans get loud for a moment. It is refused when the CPU is hotter than 75 degrees.".to_string(),
        "note\tIt blows loose surface dust out only; caked dust on a heatsink needs compressed air with the case open.".to_string(),
        format!("command\ths fans clean {seconds}"),
        "long\tyes".to_string(),
    ]))
}
