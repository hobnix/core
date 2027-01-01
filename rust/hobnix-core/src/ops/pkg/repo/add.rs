//! `pkg repo add`: writes the key and the row, fetches, and takes the repository out again when no signed release can be read.

use super::super::install::refused;
use super::super::repos;
use super::{check_confirm, tell_the_web};
use crate::Result;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::{CatalogRepository, Host, RemoteRepository, Verdict};
use regex::Regex;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

const NAME: &str = r"^[a-z][a-z0-9-]{0,40}$";
const ADDRESS: &str = r"^(https://|ssh://git@|git@)[A-Za-z0-9._:/@~+-]{3,200}$";
const LOCAL_ADDRESS: &str = r"^(https://|ssh://|git@|file://|/)[A-Za-z0-9._:/@~+-]{2,200}$";
// the regex of this workspace has no `\s` (it is built without `unicode-perl`)
const KEY: &str = r"(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(?:256|384|521)|sk-ssh-ed25519@openssh\.com)[ \t]+([A-Za-z0-9+/]{20,}={0,3})";

/// The operation `pkg repo add`.
pub(crate) struct PkgRepoAdd;

/// The repository, its public signing key (one line) and its name typed again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddInput {
    name: String,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confirm: Option<String>,
}

/// The address the plan was made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AddFacts {
    url: String,
}

fn matches(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).is_ok_and(|pattern| pattern.is_match(text))
}

/// The name and the address, as the person may give them.
fn check(input: &AddInput, host: &Host) -> Result<()> {
    let (name, url) = (input.name.as_str(), input.url.as_str());
    if !matches(NAME, name) {
        return Err(refused(
            Some("name.invalid"),
            "the repository name is a lower case word (letters, digits and dashes)".to_string(),
        ));
    }
    if repos::all(host)?.iter().any(|known| known.name == name) {
        return Err(refused(
            Some("pkg.repo-exists"),
            format!("There is a repository called {name} already."),
        ));
    }
    if let Some(default) = repos::replaced_by(host, name)? {
        return Err(refused(
            Some("pkg.repo-exists"),
            format!(
                "the name {name} belongs to the default repository {default}, which took over the old repository of that name: pick \
                 another name"
            ),
        ));
    }
    let pattern = if host.package_store().allows_local_repositories() {
        LOCAL_ADDRESS
    } else {
        ADDRESS
    };
    if !matches(pattern, url) || url.contains("..") {
        return Err(refused(
            Some("pkg.repo-url-invalid"),
            "the address must be https://..., ssh://git@... or git@host:path".to_string(),
        ));
    }
    Ok(())
}

/// The allowed-signers line: the repository as principal, the git namespace, then the type and the key of the line given.
fn signers_line(name: &str, key: Option<&str>) -> Result<String> {
    let key = key.map(str::trim).filter(|key| !key.is_empty());
    let Some(key) = key else {
        return Err(refused(
            Some("pkg.key-invalid"),
            "the public signing key of the repository is needed".to_string(),
        ));
    };
    let found = Regex::new(KEY).ok().and_then(|pattern| {
        let found = pattern.captures(key)?;
        Some(format!(
            "release@{name} namespaces=\"git\" {} {}\n",
            found.get(1)?.as_str(),
            found.get(2)?.as_str()
        ))
    });
    found.ok_or_else(|| {
        refused(
            Some("pkg.key-invalid"),
            "that is not an SSH public key (it starts with ssh-ed25519 or ssh-rsa)".to_string(),
        )
    })
}

/// Why no signed release can be read from the new repository; None when it offers at least one package.
fn unreadable(name: &str, url: &str, host: &Host) -> Option<String> {
    let described = CatalogRepository {
        name: name.to_string(),
        index: false,
        unsigned: false,
        default: false,
    };
    let remote = RemoteRepository {
        described: described.clone(),
        url: url.to_string(),
        index_address: None,
    };
    let catalog = host.package_catalog();
    match catalog.sync(&remote) {
        Ok(Verdict::Accepted(_)) => {}
        Ok(Verdict::Refused(reason)) => return Some(reason),
        Err(error) => return Some(error.to_string()),
    }
    match catalog.offers(&described) {
        Ok(Verdict::Accepted(offers)) if !offers.is_empty() => None,
        Ok(Verdict::Accepted(_)) => Some("its release lists no package".to_string()),
        Ok(Verdict::Refused(reason)) => Some(reason),
        Err(error) => Some(error.to_string()),
    }
}

impl Change for PkgRepoAdd {
    type Input = AddInput;
    type Facts = AddFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg repo add",
        summary: "Add a signed package repository",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Destructive,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 900 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg repo list: a repository that was not fetched is removed with hs pkg repo remove.",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            help: "the name of the repository",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "url",
            help: "its address",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "key",
            help: "its public signing key, one line",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
        Field {
            name: "confirm",
            help: "the name of the repository again",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
    ];

    fn targets(_input: &AddInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Packages,
            access: Access::Changes,
        }]
    }

    fn row_key(input: &AddInput) -> Option<String> {
        Some(format!("pkg-repo-add-{}", input.name))
    }

    fn plan(input: &AddInput, host: &Host) -> Result<Plan<AddFacts>> {
        check(input, host)?;
        let (name, url) = (&input.name, &input.url);
        Ok(Plan {
            steps: vec![
                format!(
                    "use {url} as a source of packages; only releases signed with the key you give are accepted"
                ),
                "fetch its newest release at once; if nothing verifies, the repository is not kept"
                    .to_string(),
            ],
            notes: vec![format!(
                "Packages run as root on this server. Only add a repository whose owner you trust ({name})."
            )],
            confirm: Some(name.clone()),
            facts: AddFacts { url: url.clone() },
        })
    }

    fn apply(input: &AddInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let name = input.name.as_str();
        check(input, host)?;
        check_confirm(name, input.confirm.as_deref())?;
        let line = signers_line(name, input.key.as_deref())?;
        let before = repos::added(host)?;
        let old_text = repos::added_text(&before);
        let mut rows = before;
        rows.push(repos::new_row(name, &input.url));
        job.step("add the repository and fetch its newest release", None)?;
        let store = host.package_store();
        store.write_signers(name, &line)?;
        store.write_repositories(&repos::added_text(&rows))?;
        if let Some(reason) = unreadable(name, &input.url, host) {
            store.write_repositories(&old_text)?;
            store.forget_repository(name)?;
            return Err(refused(
                Some("pkg.repo-unreadable"),
                format!(
                    "no signed release could be read from that address with that key (the repository was not kept): {reason}"
                ),
            ));
        }
        tell_the_web(job, host)
    }
}
