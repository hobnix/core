//! `users user-edit` and `users group-edit`: the details of a user (full name, email, description) or of a group (description). The
//! checks and the text of their refusals are those of `manage-users.sh --edit ... --dry-run`; the plan is the one of user-change.sh.

use super::{PlanFacts, USERS_CHANGE, domain, is_local, names, refused};
use crate::ops::users::ldif::{Want, base64_encoded, unfolded, value_of};
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use crate::{Result, Secret};
use serde::{Deserialize, Serialize};

/// The operation `users user-edit`.
pub(crate) struct UsersUserEdit;

/// The operation `users group-edit`.
pub(crate) struct UsersGroupEdit;

/// A user or a group and what is to change about it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EditInput {
    /// The login name of the user, or the name of the group.
    pub(crate) name: String,
    /// The changes in the order they were asked for, each `<field>=<value>` with the field `full`, `mail` or `description`; the value
    /// `-` clears the field.
    pub(crate) edits: Vec<String>,
}

const FIELDS: &[Field] = &[
    Field {
        name: "name",
        kind: FieldKind::Text,
        help: "The login name of the user, or the name of the group",
        is_required: true,
        is_positional: true,
    },
    Field {
        name: "edits",
        kind: FieldKind::TextList,
        help: "Each change as full=<name>, mail=<address> or description=<text>; a dash clears the field",
        is_required: true,
        is_positional: false,
    },
];

/// Whether a user or a group is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    User,
    Group,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::User => "user",
            Kind::Group => "group",
        }
    }
}

/// One change, as the words of the command give it.
struct Edit<'a> {
    field: &'a str,
    value: &'a str,
}

fn edits_of(input: &EditInput) -> Vec<Edit<'_>> {
    input
        .edits
        .iter()
        .filter_map(|edit| edit.split_once('='))
        .map(|(field, value)| Edit { field, value })
        .collect()
}

/// The last value asked for a field: None when the field is not named; a dash is the empty value.
fn last_value<'a>(edits: &[Edit<'a>], field: &str) -> Option<&'a str> {
    edits
        .iter()
        .rev()
        .find(|edit| edit.field == field)
        .map(|edit| if edit.value == "-" { "" } else { edit.value })
}

/// `[[ $full =~ ^([[:alnum:]_][[:alnum:]_ .'-]{0,63})?$ ]]` for text that is ASCII (the command line hands any other text to the script).
pub(super) fn is_full_name(text: &str) -> bool {
    let allowed =
        |character: char| character.is_ascii_alphanumeric() || "_ .'-".contains(character);
    let mut characters = text.chars();
    match characters.next() {
        None => true,
        Some(first) => {
            (first.is_ascii_alphanumeric() || first == '_')
                && text.chars().count() <= 64
                && characters.all(allowed)
        }
    }
}

/// `^([A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9.-]{1,190})?$`.
fn is_mail_address(text: &str) -> bool {
    let Some((local, domain_part)) = text.split_once('@') else {
        return text.is_empty();
    };
    let fits = |part: &str, extra: &str, most: usize| {
        (1..=most).contains(&part.len())
            && part
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || extra.contains(character))
    };
    fits(local, "._%+-", 64) && fits(domain_part, ".-", 190)
}

/// `^[^[:cntrl:]]{0,255}$`.
fn is_description(text: &str) -> bool {
    text.chars().count() <= 255 && !text.chars().any(char::is_control)
}

/// `builtin_group` of manage-users.sh: groups the domain needs, by the start of their name.
fn is_builtin_group(name: &str) -> bool {
    const STARTS: [&str; 11] = [
        "domain ",
        "enterprise ",
        "schema ",
        "dns",
        "cert ",
        "ras ",
        "group policy",
        "allowed ",
        "denied ",
        "read-only ",
        "protected ",
    ];
    let lower = name.to_ascii_lowercase();
    STARTS.iter().any(|start| lower.starts_with(start))
}

/// Whether the back end knows the name: the domain without regard to case, local accounts exactly.
fn is_known(host: &Host, kind: Kind, name: &str) -> Result<bool> {
    let want = if kind == Kind::User {
        Want::Users
    } else {
        Want::Groups
    };
    if is_local(host)? {
        return Ok(names(host, want).iter().any(|known| known == name));
    }
    let found = domain::directory(host, want)?;
    Ok(found
        .iter()
        .filter_map(|line| line.split('\t').next())
        .any(|known| known.eq_ignore_ascii_case(name)))
}

/// The refusals of the dry run of `--edit`, in the order of the script.
fn check(host: &Host, kind: Kind, input: &EditInput) -> Result<()> {
    let edits = edits_of(input);
    let name = input.name.as_str();
    let local = is_local(host)?;
    if local && edits.iter().any(|edit| edit.field != "full") {
        return Err(refused("Only with a domain."));
    }
    if !is_known(host, kind, name)? {
        return Err(refused(format!("No {} called '{name}'.", kind.word())));
    }
    if kind == Kind::Group && !local && is_builtin_group(name) {
        return Err(refused(format!("'{name}' is a group the domain needs.")));
    }
    if !is_full_name(last_value(&edits, "full").unwrap_or_default()) {
        return Err(refused(
            "Invalid full name: letters, digits, spaces, dot, dash and apostrophe only.",
        ));
    }
    if !is_mail_address(last_value(&edits, "mail").unwrap_or_default()) {
        return Err(refused("Invalid email address."));
    }
    if !is_description(last_value(&edits, "description").unwrap_or_default()) {
        return Err(refused(
            "Invalid description: one line, up to 255 characters.",
        ));
    }
    Ok(())
}

/// The plan, with the lines of user-change.sh.
fn plan_of(kind: Kind, input: &EditInput, host: &Host) -> Result<Plan<PlanFacts>> {
    check(host, kind, input)?;
    let edits = edits_of(input);
    let steps = edits
        .iter()
        .map(|edit| {
            let field = match edit.field {
                "mail" => "email",
                "full" => "full name",
                other => other,
            };
            if edit.value == "-" {
                format!("clear the {field}")
            } else {
                format!("set the {field} to {}", edit.value)
            }
        })
        .collect();
    let has_full = edits.iter().any(|edit| edit.field == "full");
    let notes = if kind == Kind::User && has_full {
        vec!["The login name stays as it is; only the name shown in lists and on file shares changes.".to_string()]
    } else {
        Vec::new()
    };
    let words: Vec<String> = edits
        .iter()
        .map(|edit| format!("--{} {}", edit.field, edit.value))
        .collect();
    Ok(Plan {
        steps,
        notes,
        confirm: None,
        facts: PlanFacts {
            heading: format!("change the details of {}", input.name),
            command: format!(
                "bash {} --edit {} {} {}",
                host.accounts().manage_users_script(),
                kind.word(),
                input.name,
                words.join(" ")
            ),
            late_steps: Vec::new(),
        },
    })
}

/// The change as LDIF: every value is base64, so no text can end a line or start a new attribute.
fn ldif_of(distinguished_name: &str, edits: &[Edit<'_>]) -> String {
    let mut text = format!(
        "dn:: {}\nchangetype: modify\n",
        base64_encoded(distinguished_name.as_bytes())
    );
    let mut attribute = |name: &str, value: &str| {
        text.push_str(&["replace: ", name, "\n"].concat());
        if !value.is_empty() {
            text.push_str(&[name, ":: ", &base64_encoded(value.as_bytes()), "\n"].concat());
        }
        text.push_str("-\n");
    };
    if let Some(full) = last_value(edits, "full") {
        let (given, surname) = full.rsplit_once(' ').unwrap_or((full, ""));
        attribute("displayName", full);
        attribute("givenName", given);
        attribute("sn", surname);
    }
    if let Some(mail) = last_value(edits, "mail") {
        attribute("mail", mail);
    }
    if let Some(description) = last_value(edits, "description") {
        attribute("description", description);
    }
    text
}

/// The distinguished name of the user or group, asked of the directory of the controller.
fn distinguished_name(host: &Host, kind: Kind, name: &str) -> Result<Option<String>> {
    let controller = domain::running_controller(host)?;
    let filter = match kind {
        Kind::User => {
            format!("(&(objectCategory=person)(objectClass=user)(sAMAccountName={name}))")
        }
        Kind::Group => format!("(&(objectClass=group)(sAMAccountName={name}))"),
    };
    let answer = host.incus().exec(
        &controller,
        &["ldbsearch", "-H", domain::DATABASE, &filter, "dn"],
    )?;
    Ok(unfolded(&answer)
        .iter()
        .find(|line| line.starts_with("dn:"))
        .map(|line| value_of(line)))
}

fn apply_edit(kind: Kind, input: &EditInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
    let edits = edits_of(input);
    job.step(&format!("change the details of {}", input.name), None)?;
    if is_local(host)? {
        let full = last_value(&edits, "full").unwrap_or_default();
        host.accounts().set_local_full_name(&input.name, full)?;
        return Ok(());
    }
    let Some(name) = distinguished_name(host, kind, &input.name)?.filter(|found| !found.is_empty())
    else {
        return Err(refused(format!(
            "No {} called '{}'.",
            kind.word(),
            input.name
        )));
    };
    let controller = domain::running_controller(host)?;
    let ldif = Secret::new(ldif_of(&name, &edits));
    host.incus()
        .run_in_with_input(&controller, &["ldbmodify", "-H", domain::DATABASE], &ldif)?;
    Ok(())
}

impl Change for UsersUserEdit {
    type Input = EditInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users user-edit",
        summary: "Change the details of a user",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = FIELDS;

    fn targets(_input: &EditInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &EditInput) -> Option<String> {
        Some(format!("user-user-edit-{}", input.name))
    }

    fn plan(input: &EditInput, host: &Host) -> Result<Plan<PlanFacts>> {
        plan_of(Kind::User, input, host)
    }

    fn apply(input: &EditInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        apply_edit(Kind::User, input, job, host)
    }
}

impl Change for UsersGroupEdit {
    type Input = EditInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users group-edit",
        summary: "Change the details of a group",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = FIELDS;

    fn targets(_input: &EditInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &EditInput) -> Option<String> {
        Some(format!("user-group-edit-{}", input.name))
    }

    fn plan(input: &EditInput, host: &Host) -> Result<Plan<PlanFacts>> {
        plan_of(Kind::Group, input, host)
    }

    fn apply(input: &EditInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        apply_edit(Kind::Group, input, job, host)
    }
}
