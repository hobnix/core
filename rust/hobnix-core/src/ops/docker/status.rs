//! `docker status`: Docker as `key<TAB>value` lines, as `hs sys docker status` prints them (`--status` of scripts/docker.sh): whether the
//! capability is on, the instance, who owns it, whether it runs, the manager, the size, the memory and cpus it gets, the number of apps, the
//! address and the user mapped onto the share owner. Eleven lines, `-` for an empty value. Read only.

use super::{CONTAINER, OWNER, app_rows};
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::parts::capability_is_on as is_on;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, Instance};

/// The operation `docker status`.
pub(crate) struct DockerStatus;

/// The lines, each ended by a newline.
pub(crate) struct StatusLines(String);

impl SysLines for StatusLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for DockerStatus {
    type Input = NoInput;
    type Output = StatusLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker status",
        summary: "Docker as part of hobnix: on or off, the container, manager, size, apps and address",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<StatusLines> {
        status(host).map(StatusLines)
    }
}

/// An empty value is written `-`.
fn dash(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

/// A runtime setting, empty when it is not set.
fn setting(host: &Host, key: &str) -> Result<String> {
    Ok(host.parts().setting(key)?.unwrap_or_default())
}

/// `size_of`: memory in MiB and cpus of the size; `dockerMemory` and `dockerCpus` replace them when they are digits above 0.
fn limits(host: &Host) -> Result<(String, String)> {
    let (mut memory, mut cpus) = match setting(host, "dockerSize")?.as_str() {
        "s" => ("2048".to_string(), "2".to_string()),
        "l" => ("8192".to_string(), "8".to_string()),
        _ => ("4096".to_string(), "4".to_string()),
    };
    for (key, slot) in [("dockerMemory", &mut memory), ("dockerCpus", &mut cpus)] {
        let value = setting(host, key)?;
        let is_digits = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
        if is_digits && value.parse::<i64>().is_ok_and(|number| number > 0) {
            *slot = value;
        }
    }
    Ok((memory, cpus))
}

/// `mapped_user`: `uid:gid` of the lines `uid 1000 <uid>` and `gid 100 <gid>` of `raw.idmap`; empty when one is missing.
fn mapped(host: &Host, container: &InstanceName) -> String {
    let idmap = host
        .incus()
        .config_value(container, "raw.idmap")
        .unwrap_or_default();
    let first = |prefix: &str| {
        idmap.lines().find_map(|line| {
            let digits = line.strip_prefix(prefix)?;
            (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| digits.to_string())
        })
    };
    match (first("uid 1000 "), first("gid 100 ")) {
        (Some(uid), Some(gid)) => format!("{uid}:{gid}"),
        _ => String::new(),
    }
}

/// Whether the row `state` of `docker status` says `on`: hobnix owns the container and the capability is on.
pub(crate) fn is_state_on(host: &Host) -> Result<bool> {
    let instances = host.incus().instances().unwrap_or_default();
    let owned = instances.iter().any(|instance| {
        instance.name == CONTAINER && instance.managed_by.as_deref() == Some(OWNER)
    });
    Ok(owned && is_on("docker", host)?)
}

pub(super) fn status(host: &Host) -> Result<String> {
    let instances = host.incus().instances().unwrap_or_default();
    let found: Option<&Instance> = instances.iter().find(|instance| instance.name == CONTAINER);
    let owned = found.is_some_and(|instance| instance.managed_by.as_deref() == Some(OWNER));
    let running =
        owned && found.is_some_and(|instance| instance.status.as_deref() == Some("Running"));
    let on = owned && is_on("docker", host)?;
    let size = setting(host, "dockerSize")?;
    let (memory, cpus) = limits(host)?;
    let children = app_rows(host)?.lines().count();
    let address = found
        .filter(|_| running)
        .and_then(|instance| instance.ipv4.clone())
        .unwrap_or_default();
    let mapped = match InstanceName::try_from(CONTAINER.to_string()) {
        Ok(container) if owned => mapped(host, &container),
        _ => String::new(),
    };
    let rows = [
        ("state", if on { "on" } else { "off" }.to_string()),
        (
            "instance",
            if found.is_some() { CONTAINER } else { "-" }.to_string(),
        ),
        ("owned", if owned { "yes" } else { "no" }.to_string()),
        ("running", if running { "yes" } else { "no" }.to_string()),
        (
            "manager",
            dash(&host.docker_state().manager_name()?).to_string(),
        ),
        (
            "size",
            if size.is_empty() {
                "m".to_string()
            } else {
                size
            },
        ),
        ("memory", memory),
        ("cpus", cpus),
        ("children", children.to_string()),
        ("address", dash(&address).to_string()),
        ("mapped", dash(&mapped).to_string()),
    ];
    let mut lines = String::new();
    for (key, value) in &rows {
        lines.push_str(&[key, "\t", value, "\n"].concat());
    }
    Ok(lines)
}
