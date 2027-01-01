//! `pkg install`: a new copy of a package of a repository with a signed index (`install` of `scripts/pkg_repo.py`). The newest verified
//! release is staged, checked by `pkg.py stage-check` (the one place of those rules), put in the place of the installed copy and
//! recorded. What it cannot do yet (a capability, a blueprint, a repository without an index) is refused with the command to use.

use super::show::release_of;
use super::verified::{Verified, verified_package};
use crate::locks::InstanceName;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::VendorSource;
use crate::system::{Host, PackagePin, PackageRecord, StageAnswer, StageCheck, UnitName, Verdict};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use toml::Value as Toml;

mod events;
pub(crate) mod update;

#[cfg(test)]
pub(super) mod tests;

/// The topic of the live state that a changed package counts up.
const CHANGED_TOPIC: &str = "event:pkg.changed";

/// The operation `pkg install`.
pub(crate) struct PkgInstall;

/// Which package, and from which repository when more than one has it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InstallInput {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
}

/// The release the plan was made for; another one by the start is a changed plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReleaseFacts {
    repository: String,
    version: String,
    commit: String,
    tag: String,
}

/// Why an install is refused, with the stable code of scripts/lib/error-codes.tsv when there is one.
#[derive(Debug)]
pub struct InstallRefusal {
    code: Option<String>,
    reason: String,
}

impl InstallRefusal {
    /// The code of the refusal.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }
}

impl fmt::Display for InstallRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for InstallRefusal {}

pub(super) fn refused(code: Option<&str>, reason: String) -> Error {
    Error::refused(reason.clone()).because(InstallRefusal {
        code: code.map(str::to_string),
        reason,
    })
}

/// What a verified release gives the install.
struct Release {
    pin: PackagePin,
    facts: ReleaseFacts,
    verified: Verified,
}

/// The newest verified release, when this operation can install it.
fn release(
    name: &str,
    repo: Option<&str>,
    verb: &str,
    takes_capability: bool,
    host: &Host,
) -> Result<Release> {
    let verified = verified_package(host, name, repo)?;
    let kind = verified.manifest.get("kind").and_then(Toml::as_str);
    if kind == Some("blueprint") {
        return Err(refused(
            Some("pkg.blueprint"),
            format!("{name} is a blueprint: hs blueprint apply {name}"),
        ));
    }
    let by_the_script = || refused(None, format!("{name}: use hs pkg {verb} {name}"));
    if kind == Some("capability") && !takes_capability {
        return Err(by_the_script());
    }
    let Some(pin) = verified.pin()? else {
        return Err(by_the_script());
    };
    let (tag, commit) = release_of(host, &verified)?;
    let version = verified
        .listed
        .offer
        .entry
        .get("version")
        .and_then(Value::as_str);
    let facts = ReleaseFacts {
        repository: verified.listed.repository.clone(),
        version: version.unwrap_or_default().to_string(),
        commit,
        tag,
    };
    refuse_other_repository(name, &facts.repository, host)?;
    Ok(Release {
        pin,
        facts,
        verified,
    })
}

/// A copy from another repository is never replaced by a package of the same name: switching is a removal first.
fn refuse_other_repository(name: &str, repository: &str, host: &Host) -> Result<()> {
    match host.package_store().installed_from(name)? {
        Some(home) if home != repository => Err(refused(
            Some("pkg.other-repo"),
            format!(
                "{name} is installed from {home}; the package of the same name in {repository} would replace it. To switch on \
                 purpose: hs pkg remove {name}, then hs pkg install {name} --repo {repository}"
            ),
        )),
        _ => Ok(()),
    }
}

/// Writes the copy where it is staged and lets the checks of an install read it.
fn stage_and_check(
    name: &str,
    release: &Release,
    accepted: Option<&str>,
    host: &Host,
) -> Result<()> {
    let store = host.package_store();
    store.clear_staging(name)?;
    let folder = store.staging_folder(name);
    match host.package_folders().stage(&release.pin, &folder)? {
        Verdict::Accepted(()) => {}
        Verdict::Refused(reason) => return Err(refused(None, reason)),
    }
    let answer = host.scripts().stage_check(&StageCheck {
        name,
        folder: &folder.display().to_string(),
        repository: &release.facts.repository,
        tag: &release.facts.tag,
        accepted,
    })?;
    match answer {
        StageAnswer::Passed => Ok(()),
        StageAnswer::Refused { reason, code } => Err(refused(code.as_deref(), reason)),
    }
}

/// The services of the package and of those that use it start again when they run, so that they run the new code and read the keys.
fn restart_services(name: &str, host: &Host) -> Result<()> {
    let current = host.package_store().current_folder();
    let services = host
        .scripts()
        .package_services(&current.display().to_string(), name)?;
    for service in services {
        // a name that is no plain word is no unit of a package
        let Ok(plain) = InstanceName::try_from(service) else {
            continue;
        };
        let unit = UnitName::for_package_service(&plain);
        if host.systemd().is_unit_active(unit.as_str()) {
            host.systemd().restart_unit(&unit)?;
        }
    }
    Ok(())
}

/// What follows the install. It has happened, so a failure here is a step of the job that says so, never its end.
fn follow_up(
    release: &Release,
    is_changed: bool,
    job: &mut dyn JobContext,
    host: &Host,
) -> Result<()> {
    let name = release.verified.name();
    let events = events::text(&name, &release.verified.manifest);
    if let Err(error) = host.package_store().write_events(&name, events.as_deref()) {
        job.step(&format!("its events were not installed: {error}"), None)?;
    }
    if is_changed && let Err(error) = restart_services(&name, host) {
        job.step(&format!("restart its service by hand: {error}"), None)?;
    }
    if let Err(error) = host.scripts().refresh_topics(&[CHANGED_TOPIC.to_string()]) {
        job.step(&format!("the web interface was not told: {error}"), None)?;
    }
    Ok(())
}

impl Change for PkgInstall {
    type Input = InstallInput;
    type Facts = ReleaseFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg install",
        summary: "Install a package from a repository with a signed index",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 900 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg list: the package may be installed, or the copy in previous/ is the one before.",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            help: "the name of the package",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "repo",
            help: "the repository, when more than one has the package",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
    ];

    fn targets(_input: &InstallInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Packages,
            access: Access::Changes,
        }]
    }

    fn row_key(input: &InstallInput) -> Option<String> {
        Some(format!("pkg-install-{}", input.name))
    }

    fn plan(input: &InstallInput, host: &Host) -> Result<Plan<ReleaseFacts>> {
        let release = release(&input.name, input.repo.as_deref(), "install", false, host)?;
        let facts = release.facts;
        let step = format!(
            "install {} {} from {} ({})",
            input.name, facts.version, facts.repository, facts.tag
        );
        Ok(Plan {
            steps: vec![step],
            notes: vec!["It runs as root: its permissions are declared, not enforced.".to_string()],
            confirm: None,
            facts,
        })
    }

    fn apply(input: &InstallInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        install(&input.name, input.repo.as_deref(), false, job, host)
    }
}

/// Fetches the newest verified release into `current/`; a bundle takes capability packages too, whose Nix module is then copied
/// into the checkout.
pub(super) fn install(
    name: &str,
    repo: Option<&str>,
    takes_capability: bool,
    job: &mut dyn JobContext,
    host: &Host,
) -> Result<()> {
    job.step("check and stage the release", None)?;
    let release = release(name, repo, "install", takes_capability, host)?;
    if let Err(error) = stage_and_check(name, &release, None, host) {
        // the refusal is the answer; a copy that cannot be removed is removed by the next install
        let _left = host.package_store().clear_staging(name);
        return Err(error);
    }
    job.step("install it", None)?;
    let facts = &release.facts;
    let record = PackageRecord {
        version: facts.version.clone(),
        repository: facts.repository.clone(),
        commit: facts.commit.clone(),
        tag: facts.tag.clone(),
    };
    let is_changed = host.package_store().put_in_place(name, &record)?;
    copy_module(&release, host)?;
    follow_up(&release, is_changed, job, host)
}

/// A capability keeps its Nix module in the checkout, where the rebuild reads it; one without a module keeps none.
fn copy_module(release: &Release, host: &Host) -> Result<()> {
    let manifest = &release.verified.manifest;
    if manifest.get("kind").and_then(Toml::as_str) != Some("capability") {
        return Ok(());
    }
    let name = release.verified.name();
    if manifest
        .get("module")
        .and_then(Toml::as_str)
        .is_none_or(str::is_empty)
    {
        host.package_tools().unvendor(&name)?;
        return Ok(());
    }
    let folder = host.package_store().current_folder().join(&name);
    let entry = &release.verified.listed.offer.entry;
    let source = VendorSource {
        repository: release.facts.repository.clone(),
        tag: release.facts.tag.clone(),
        commit: release.facts.commit.clone(),
        path: entry
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    };
    match host
        .bundle_tools()
        .vendor(&folder.display().to_string(), &source)?
    {
        None => Ok(()),
        Some(reason) => Err(refused(None, reason)),
    }
}
