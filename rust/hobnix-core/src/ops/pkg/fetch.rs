//! `pkg fetch`: reads the package repositories again, checks their signatures and keeps what verifies (`fetch` of `scripts/pkg.sh` and
//! `scripts/pkg_repo.py`). A repository that fails keeps what it had; the others are still fetched and the job then fails with the reasons.

use super::install::refused;
use super::repos::{self, Repository};
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::{CatalogRepository, Host, RemoteRepository, Synced, Verdict};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

const CHANGED_TOPIC: &str = "event:pkg.changed";

/// The operation `pkg fetch`.
pub(crate) struct PkgFetch;

/// One repository, or every one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FetchInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
}

/// The repositories the plan was made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FetchFacts {
    repositories: Vec<String>,
}

fn chosen(input: &FetchInput, host: &Host) -> Result<Vec<Repository>> {
    let mut all = repos::all(host)?;
    if let Some(wanted) = &input.repo {
        all.retain(|repository| &repository.name == wanted);
        if all.is_empty() {
            return Err(refused(
                Some("pkg.repo-unknown"),
                format!("There is no repository {wanted}."),
            ));
        }
    }
    Ok(all)
}

fn remote(repository: &Repository) -> RemoteRepository {
    RemoteRepository {
        described: CatalogRepository {
            name: repository.name.clone(),
            index: repository.index,
            unsigned: repository.unsigned,
            default: repository.default,
        },
        url: repository.address.clone(),
        index_address: repository.index_address.clone(),
    }
}

/// The line of a repository that was fetched.
fn fetched(name: &str, synced: &Synced) -> String {
    let commit = synced.commit.get(..12).unwrap_or(&synced.commit);
    let commit = if commit.is_empty() { "-" } else { commit };
    format!("{name}: {} ({commit})", synced.tag)
}

impl Change for PkgFetch {
    type Input = FetchInput;
    type Facts = FetchFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg fetch",
        summary: "Read the package repositories again and check their signatures",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 1800 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Run it again: a repository that was not finished keeps what it had.",
        },
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "repo",
        help: "one repository, else every one",
        is_required: false,
        is_positional: true,
        kind: FieldKind::Text,
    }];

    fn targets(_input: &FetchInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Packages,
            access: Access::Changes,
        }]
    }

    fn row_key(input: &FetchInput) -> Option<String> {
        Some(match &input.repo {
            Some(name) => format!("pkg-fetch-{name}"),
            None => "pkg-fetch".to_string(),
        })
    }

    fn plan(input: &FetchInput, host: &Host) -> Result<Plan<FetchFacts>> {
        let repositories: Vec<String> = chosen(input, host)?
            .into_iter()
            .map(|repository| repository.name)
            .collect();
        let which = input.repo.as_deref().unwrap_or("every repository");
        Ok(Plan {
            steps: vec![format!(
                "fetch {which} and find the newest release whose signature verifies"
            )],
            notes: vec![
                "Nothing is installed or changed; the list of packages is refreshed.".to_string(),
            ],
            confirm: None,
            facts: FetchFacts { repositories },
        })
    }

    fn apply(input: &FetchInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let mut failed = Vec::new();
        // only the last step of a job is kept, so it says what every repository gave
        let mut said = Vec::new();
        for repository in chosen(input, host)? {
            let name = repository.name.clone();
            job.step(&format!("fetch {name}"), None)?;
            // one repository that cannot be reached does not keep the others from being read
            match host.package_catalog().sync(&remote(&repository)) {
                Ok(Verdict::Accepted(synced)) => {
                    said.push(fetched(&name, &synced));
                    said.extend(
                        synced
                            .warnings
                            .iter()
                            .map(|text| format!("warning: {text}")),
                    );
                }
                // the reasons of git do not name the repository; those of the checks do
                Ok(Verdict::Refused(reason)) if reason.starts_with(&format!("{name}:")) => {
                    failed.push(reason);
                }
                Ok(Verdict::Refused(reason)) => failed.push(format!("{name}: {reason}")),
                Err(error) => failed.push(format!("{name}: {error}")),
            }
        }
        if let Err(error) = host.scripts().migrate_repositories() {
            job.step(&format!("installed packages were not moved: {error}"), None)?;
        }
        if let Err(error) = host.scripts().refresh_topics(&[CHANGED_TOPIC.to_string()]) {
            job.step(&format!("the web interface was not told: {error}"), None)?;
        }
        if !said.is_empty() {
            job.step(&said.join("\n"), None)?;
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(Error::failed(failed.join("\n")))
        }
    }
}
