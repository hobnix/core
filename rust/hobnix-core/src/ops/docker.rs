//! `docker list` and `docker containers`: the apps and the containers in Docker as `hs sys docker list` and `hs sys docker containers`
//! print them (`--list` and `--containers` of scripts/docker.sh): nothing when the container `docker` is not owned by the capability, not
//! running, or does not answer within 8 seconds. The lines are those of the script, byte for byte (tests/docker-reads-rust.sh compares them),
//! sorted by name as `sort` does in the C locale. Read only.

use crate::Result;
use crate::locks::InstanceName;
use crate::ops::{Caller, Declaration, Field, NoInput, Operation, Read, Role, SysLines, Target};
use crate::system::Host;
use std::time::Duration;

mod apps;
mod apps_parse;
mod apps_script;
mod health;
mod logs;
mod registries;
mod registry_plan;
mod registry_remove;
mod rows;
mod status;

#[cfg(test)]
mod status_tests;

pub(crate) use apps::DockerApps;
pub(crate) use health::DockerHealth;
pub(crate) use logs::DockerLogs;
pub(crate) use registries::DockerRegistries;
pub(crate) use registry_plan::DockerRegistryPlan;
pub use registry_plan::RegistryRefusal;
pub(crate) use registry_remove::DockerRegistryRemove;
pub(crate) use status::{DockerStatus, is_state_on};

/// The container the capability owns.
pub(super) const CONTAINER: &str = "docker";
/// A call into the container is stopped after this (`timeout 8`).
const LIMIT: Duration = Duration::from_secs(8);
/// The capability that owns the container (`user.hs.managed_by`).
pub(super) const OWNER: &str = "docker";

/// The operation `docker list`.
pub(crate) struct DockerList;

/// The operation `docker containers`.
pub(crate) struct DockerContainers;

/// The lines, each ended by a newline.
pub(crate) struct DockerLines(String);

impl SysLines for DockerLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for DockerList {
    type Input = NoInput;
    type Output = DockerLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker list",
        summary: "The apps (compose projects) that run in Docker, with state and ports",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<DockerLines> {
        app_rows(host).map(DockerLines)
    }
}

/// The lines of `docker list`; nothing when Docker is off, stopped or does not answer.
pub(super) fn app_rows(host: &Host) -> Result<String> {
    let Some(container) = running_container(host) else {
        return Ok(String::new());
    };
    let Some(raw) = inside(host, &container, &rows::PS_APPS) else {
        return Ok(String::new());
    };
    let skip = host.docker_state().manager_project()?;
    let kept = inside(host, &container, &rows::KEPT_APPS).unwrap_or_default();
    Ok(rows::apps(&raw, &skip, &rows::kept_names(&kept)))
}

impl Read for DockerContainers {
    type Input = NoInput;
    type Output = DockerLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker containers",
        summary: "Every container in Docker with its project and state",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<DockerLines> {
        let Some(container) = running_container(host) else {
            return Ok(DockerLines(String::new()));
        };
        let Some(raw) = inside(host, &container, &rows::PS_CONTAINERS) else {
            return Ok(DockerLines(String::new()));
        };
        Ok(DockerLines(rows::containers(&raw)))
    }
}

/// The container when the capability owns it and it runs (`owned && running`); None when Incus does not answer.
pub(super) fn running_container(host: &Host) -> Option<InstanceName> {
    let instances = host.incus().instances().ok()?;
    let found = instances
        .iter()
        .find(|instance| instance.name == CONTAINER)?;
    let owned = found.managed_by.as_deref() == Some(OWNER);
    let running = found.status.as_deref() == Some("Running");
    (owned && running)
        .then(|| InstanceName::try_from(CONTAINER.to_string()).ok())
        .flatten()
}

/// What a command prints inside the container; None when it fails or takes longer than the limit.
fn inside(host: &Host, container: &InstanceName, command: &[&str]) -> Option<String> {
    host.incus().exec_within(container, command, LIMIT).ok()
}

/// The Docker reads, kept apart so that the list in `ops::all` stays short.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation::read::<DockerList>(),
        Operation::read::<DockerContainers>(),
        Operation::read::<DockerApps>(),
        Operation::read::<DockerHealth>(),
        Operation::read::<DockerRegistries>(),
        Operation::read::<DockerRegistryPlan>(),
        Operation::of_change::<DockerRegistryRemove>(),
        Operation::read::<DockerStatus>(),
        Operation::read::<DockerLogs>(),
    ]
}
