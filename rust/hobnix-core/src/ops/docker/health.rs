//! `docker health`: the checks of the capability page as `hs sys docker health` prints them (`--health` of scripts/docker.sh): three lines
//! `id<TAB>state<TAB>-<TAB>-<TAB>reason` for the container, the share `apps` (it must be on an apps pool) and the mount of that share in Docker.
//! The state is `ok`, `fail` or `off`; only a container hobnix owns is checked. Read only.

use super::{CONTAINER, DockerLines, LIMIT, OWNER};
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, Target};
use crate::pools::share_role;
use crate::system::Host;

/// The operation `docker health`.
pub(crate) struct DockerHealth;

/// The share the apps live on.
const APPS_SHARE: &str = "apps";

impl Read for DockerHealth {
    type Input = NoInput;
    type Output = DockerLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker health",
        summary: "The checks of Docker: the container, the share apps and its mount",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<DockerLines> {
        Ok(DockerLines(rows(host)?))
    }
}

/// One check: its state and the reason in a sentence.
struct Check {
    state: &'static str,
    reason: String,
}

fn check(state: &'static str, reason: impl Into<String>) -> Check {
    Check {
        state,
        reason: reason.into(),
    }
}

/// The three lines.
fn rows(host: &Host) -> Result<String> {
    let instances = host.incus().instances().unwrap_or_default();
    let found = instances.iter().find(|instance| instance.name == CONTAINER);
    let owned = found.is_some_and(|instance| instance.managed_by.as_deref() == Some(OWNER));
    let running = found.is_some_and(|instance| instance.status.as_deref() == Some("Running"));
    let checks = if owned {
        let container = check_container(running);
        let share = check_share(host)?;
        let mount = check_mount(host, running)?;
        [container, share, mount]
    } else {
        let off = "Nothing to check while Docker is off.";
        [
            check(
                "off",
                "Docker is off: there is no container docker made by hobnix.",
            ),
            check("off", off),
            check("off", off),
        ]
    };
    let ids = ["container", "share", "mount"];
    Ok(ids
        .iter()
        .zip(checks)
        .map(|(id, one)| [id, "\t", one.state, "\t-\t-\t", &one.reason, "\n"].concat())
        .collect())
}

fn check_container(running: bool) -> Check {
    if running {
        check("ok", "The container docker runs.")
    } else {
        check("fail", "The container docker is stopped.")
    }
}

fn check_share(host: &Host) -> Result<Check> {
    Ok(
        if share_role(host, APPS_SHARE)?.as_deref() == Some("apps") {
            check("ok", "The share apps is on the SSD pool.")
        } else {
            check(
                "fail",
                "The share apps is missing on the SSD pool. Fix: hs docker enable",
            )
        },
    )
}

fn check_mount(host: &Host, running: bool) -> Result<Check> {
    if !running {
        return Ok(check("off", "Checked when the container runs."));
    }
    let root = host.docker_state().apps_root()?;
    Ok(if mounted(host, &root) {
        check(
            "ok",
            format!("The share apps is mounted in Docker at {root}."),
        )
    } else {
        check(
            "fail",
            format!("The share apps is not mounted in Docker at {root}. Fix: hs docker enable"),
        )
    })
}

/// `mountpoint -q <root>` inside the container (`docker_apps_mounted`).
fn mounted(host: &Host, root: &str) -> bool {
    InstanceName::try_from(CONTAINER.to_string())
        .ok()
        .is_some_and(|container| {
            host.incus()
                .exec_within(
                    &container,
                    &["sh", "-c", r#"mountpoint -q "$1""#, "sh", root],
                    LIMIT,
                )
                .is_ok()
        })
}
