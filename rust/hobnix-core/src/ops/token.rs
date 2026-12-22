//! `token plan`: what creating or revoking an API token would do, the read of `hs sys token plan <action>` (scripts/token-change.sh `plan`):
//! `status ok`, the lines of the plan. A refusal is an error that carries its code (scripts/lib/error-codes.tsv) as its cause. Nothing is
//! written: the token is made or revoked by `sys token start`, which stays on the script.

use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::{Host, TokenRequest};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

#[cfg(test)]
mod tests;

/// The operation `token plan`.
pub(crate) struct TokenPlan;

/// What the plan is asked for: the words of the call, as they were typed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TokenPlanInput {
    /// `create` or `revoke`.
    pub(crate) action: String,
    /// The name of the token.
    pub(crate) name: String,
    /// The role of the new token; `viewer` when it is not given.
    #[serde(default)]
    pub(crate) role: Option<String>,
    /// How many days it lives; 90 when it is not given.
    #[serde(default)]
    pub(crate) days: Option<String>,
    /// The person who asks, whose the token is.
    #[serde(default)]
    pub(crate) by: Option<String>,
    /// The role of the person who asks.
    #[serde(default)]
    pub(crate) cap: Option<String>,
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
pub enum TokenRefusal {
    /// Who asks (the person or the role) was not given (`token.caller-missing`).
    CallerMissing,
    /// The role of who asks does not exist (`token.role-unknown`).
    RoleUnknown,
    /// The days are not a number (`token.days-invalid`).
    DaysInvalid,
    /// The store does not make a token with these values (`token.invalid`).
    Invalid,
    /// There is no token with this name, or it is somebody else's (`token.not-found`).
    NotFound,
}

impl TokenRefusal {
    /// The code of the refusal.
    pub fn code(self) -> &'static str {
        match self {
            TokenRefusal::CallerMissing => "token.caller-missing",
            TokenRefusal::RoleUnknown => "token.role-unknown",
            TokenRefusal::DaysInvalid => "token.days-invalid",
            TokenRefusal::Invalid => "token.invalid",
            TokenRefusal::NotFound => "token.not-found",
        }
    }

    fn refused(self, reason: impl Into<String>) -> Error {
        Error::refused(reason.into()).because(self)
    }
}

impl fmt::Display for TokenRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for TokenRefusal {}

impl Read for TokenPlan {
    type Input = TokenPlanInput;
    type Output = PlanLines;

    const DECLARATION: Declaration = Declaration {
        name: "token plan",
        summary: "What creating or revoking an API token would do",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "create or revoke",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "The name of the token",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "role",
            kind: FieldKind::Text,
            help: "viewer, app-manager or admin; viewer when it is not given",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "days",
            kind: FieldKind::Text,
            help: "How many days the token lives, 1 to 365; 90 when it is not given",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "by",
            kind: FieldKind::Text,
            help: "The person who asks; the token is theirs",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "cap",
            kind: FieldKind::Text,
            help: "The role of the person who asks; the token never has more",
            is_required: false,
            is_positional: false,
        },
    ];

    /// None: the plan only reads.
    fn targets(_input: &TokenPlanInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &TokenPlanInput, host: &Host) -> Result<PlanLines> {
        let by = input.by.as_deref().unwrap_or_default();
        let cap = input.cap.as_deref().unwrap_or_default();
        if by.is_empty() || cap.is_empty() {
            return Err(TokenRefusal::CallerMissing.refused("who asks is missing"));
        }
        if !matches!(cap, "viewer" | "app-manager" | "admin") {
            return Err(TokenRefusal::RoleUnknown.refused("unknown role of the person who asks"));
        }
        let days_text = input.days.as_deref().unwrap_or("90");
        if days_text.is_empty() || !days_text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(TokenRefusal::DaysInvalid.refused("the days are a number (1 to 365)"));
        }
        let role = input.role.as_deref().unwrap_or("viewer");
        match input.action.as_str() {
            "create" => create(input, by, cap, role, days_text, host),
            "revoke" => revoke(input, by, cap, host),
            other => Err(Error::refused(format!("unknown action {other}"))),
        }
    }
}

/// `days` of `hobnix token-store`: a whole number; one too long for the type is out of range, not a wrong word.
fn days_of(text: &str) -> i64 {
    text.parse().unwrap_or(i64::MAX)
}

fn create(
    input: &TokenPlanInput,
    by: &str,
    cap: &str,
    role: &str,
    days_text: &str,
    host: &Host,
) -> Result<PlanLines> {
    let admin = host.machine().admin_user()?;
    let request = TokenRequest {
        name: &input.name,
        owner: by,
        realm: if by == admin { "local" } else { "domain" },
        role,
        days: days_of(days_text),
        cap: Some(cap),
    };
    if let Some(problem) = host.tokens().problem(&request) {
        let reason = if problem.is_empty() {
            "the token cannot be created".to_string()
        } else {
            problem
        };
        return Err(TokenRefusal::Invalid.refused(reason));
    }
    let name = &input.name;
    Ok(PlanLines(vec![
        "status\tok".to_string(),
        format!("heading\tcreate the API token {name}"),
        format!("step\tmake a token for {by} with the role {role} that ends in {days_text} days; only its hash is stored in /var/lib/hs/api-tokens.json"),
        "note\tThe token is shown once, right after this step. A token cannot create tokens or use users, secrets or unlock.".to_string(),
        format!("command\ths token create {name} --role {role} --days {days_text}"),
        "long\tno".to_string(),
    ]))
}

fn revoke(input: &TokenPlanInput, by: &str, cap: &str, host: &Host) -> Result<PlanLines> {
    let name = &input.name;
    let not_found = || TokenRefusal::NotFound.refused("there is no token with this name");
    let owner = host.tokens().owner_of(name).ok_or_else(not_found)?;
    if cap != "admin" && owner != by {
        return Err(not_found());
    }
    Ok(PlanLines(vec![
        "status\tok".to_string(),
        format!("heading\trevoke the API token {name}"),
        format!("step\tremove the token {name} (owner {owner}) from /var/lib/hs/api-tokens.json"),
        format!("command\ths token revoke {name}"),
        format!(
            "danger\tEvery program that uses the token '{name}' stops working at once. This cannot be undone: create a new token for it."
        ),
        format!("confirm_name\t{name}"),
        "long\tno".to_string(),
    ]))
}
