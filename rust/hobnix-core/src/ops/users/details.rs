//! `users details` and `users group-details`: the fields of one user (full name, mail, description) or one group (description) that the
//! interface lets a person edit, one line `key<TAB>value` each, an empty value written `-` (`manage-users.sh --details`).

use super::ldif::{Want, base64_decoded, unfolded};
use super::list::UserLines;
use super::{backend, domain};
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, Target};
use crate::system::{Host, UsersBackend};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operation `users details`.
pub(crate) struct UsersDetails;

/// The operation `users group-details`.
pub(crate) struct UsersGroupDetails;

/// Whose fields to read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NameInput {
    /// The login name of the user, or the name of the group.
    pub(crate) name: String,
}

const USER_FIELDS: &[Field] = &[Field {
    name: "name",
    kind: FieldKind::Text,
    help: "The login name of the user",
    is_required: true,
    is_positional: true,
}];

const GROUP_FIELDS: &[Field] = &[Field {
    name: "name",
    kind: FieldKind::Text,
    help: "The name of the group",
    is_required: true,
    is_positional: true,
}];

impl Read for UsersDetails {
    type Input = NameInput;
    type Output = UserLines;

    const DECLARATION: Declaration = Declaration {
        name: "users details",
        summary: "The editable fields of one user",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = USER_FIELDS;

    fn targets(_input: &NameInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &NameInput, host: &Host) -> Result<UserLines> {
        let name = input.name.as_str();
        let lines = match backend(host)? {
            UsersBackend::Domain => {
                let known = known_name(host, Want::Users, name)?;
                let filter =
                    format!("(&(objectCategory=person)(objectClass=user)(sAMAccountName={known}))");
                domain_fields(host, &filter, &["displayName", "mail", "description"])?
            }
            UsersBackend::Local => {
                if !host
                    .accounts()
                    .passdb()?
                    .iter()
                    .any(|account| account.name == name)
                {
                    return Err(no_such("user", name));
                }
                let full = host.accounts().full_name(name)?;
                let shown = if full.is_empty() { "-" } else { full.as_str() };
                vec![
                    format!("full\t{shown}"),
                    "mail\t-".to_string(),
                    "description\t-".to_string(),
                ]
            }
        };
        Ok(UserLines(lines))
    }
}

impl Read for UsersGroupDetails {
    type Input = NameInput;
    type Output = UserLines;

    const DECLARATION: Declaration = Declaration {
        name: "users group-details",
        summary: "The editable fields of one group",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = GROUP_FIELDS;

    fn targets(_input: &NameInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &NameInput, host: &Host) -> Result<UserLines> {
        let name = input.name.as_str();
        let lines = match backend(host)? {
            UsersBackend::Domain => {
                let known = known_name(host, Want::Groups, name)?;
                let filter = format!("(&(objectClass=group)(sAMAccountName={known}))");
                domain_fields(host, &filter, &["description"])?
            }
            UsersBackend::Local => {
                if !host
                    .accounts()
                    .shared_groups()?
                    .iter()
                    .any(|group| group.name == name)
                {
                    return Err(no_such("group", name));
                }
                vec!["description\t-".to_string()]
            }
        };
        Ok(UserLines(lines))
    }
}

fn no_such(kind: &str, name: &str) -> Error {
    Error::refused(format!("No {kind} called '{name}'."))
}

/// The name as the directory writes it, when the directory has a user or a group called `name` (the shell compares without regard to
/// case, whole names, with `grep -qixF`). The filter of the search is made of this name, never of the text that was typed.
fn known_name(host: &Host, want: Want, name: &str) -> Result<String> {
    let kind = if want == Want::Users { "user" } else { "group" };
    domain::directory(host, want)?
        .into_iter()
        .filter_map(|line| line.split('\t').next().map(str::to_string))
        .find(|known| known.eq_ignore_ascii_case(name))
        .ok_or_else(|| no_such(kind, name))
}

/// `ldb_val` of manage-users.sh: the value of `attr: value`, or of `attr:: base64` decoded, without the line ends at its end.
fn ldb_value(line: &str) -> String {
    let after = line.split_once(':').map_or("", |(_, rest)| rest);
    if let Some(encoded) = after.strip_prefix(':') {
        let decoded =
            String::from_utf8_lossy(&base64_decoded(encoded.get(1..).unwrap_or_default()))
                .into_owned();
        return decoded.trim_end_matches('\n').to_string();
    }
    after.strip_prefix(' ').unwrap_or(after).to_string()
}

/// `ldb_fields` and the awk program after it: one line `attribute<TAB>value` for each attribute (an empty value stays empty at first),
/// `displayName` called `full`, an empty value written `-`. A value with a line end makes more lines, which the awk program takes one by
/// one, as the shell does.
fn domain_fields(host: &Host, filter: &str, attributes: &[&str]) -> Result<Vec<String>> {
    let controller = domain::running_controller(host)?;
    let mut command = vec!["ldbsearch", "-H", domain::DATABASE, filter];
    command.extend_from_slice(attributes);
    let text = host.incus().exec(&controller, &command)?;
    let found = unfolded(&text);
    let mut printed = String::new();
    for attribute in attributes {
        let one = format!("{}:", attribute.to_lowercase());
        let line = found.iter().find(|line| {
            let lower = line.to_lowercase();
            lower
                .strip_prefix(&one)
                .is_some_and(|rest| rest.starts_with(' ') || rest.starts_with(": "))
        });
        let value = line.map(|line| ldb_value(line)).unwrap_or_default();
        printed.push_str(attribute);
        printed.push('\t');
        printed.push_str(&value);
        printed.push('\n');
    }
    Ok(printed
        .lines()
        .map(|line| {
            let mut fields = line.split('\t');
            let key = match fields.next().unwrap_or_default() {
                "displayName" => "full",
                other => other,
            };
            let value = fields
                .next()
                .filter(|value| !value.is_empty())
                .unwrap_or("-");
            format!("{key}\t{value}")
        })
        .collect())
}
