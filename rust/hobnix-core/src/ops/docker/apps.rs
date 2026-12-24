//! `docker apps`: the apps with everything the web page shows, as `hs sys docker apps` prints it (`--apps` of scripts/docker.sh): name, parent,
//! project, state, running/total, ports, address, images, how it is managed, update and what the files say. Read only; Docker off, stopped or not
//! answering gives no rows.

use super::apps_parse::{Facts, Project, Verdict, parse};
use super::apps_script::SCRIPT;
use super::rows::{is_app_name, port_list};
use super::{CONTAINER, DockerLines, inside, running_container};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, Target};
use crate::system::Host;

/// The operation `docker apps`.
pub(crate) struct DockerApps;

impl Read for DockerApps {
    type Input = NoInput;
    type Output = DockerLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker apps",
        summary: "The apps in Docker with state, ports, images, how they are managed and whether the files changed",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<DockerLines> {
        Ok(DockerLines(app_lines(host)?))
    }
}

/// The rows; nothing when Docker is off, stopped or the script does not finish in time.
pub(super) fn app_lines(host: &Host) -> Result<String> {
    let Some(container) = running_container(host) else {
        return Ok(String::new());
    };
    let Some(raw) = inside(host, &container, &["sh", "-c", SCRIPT]) else {
        return Ok(String::new());
    };
    let skip = host.docker_state().manager_project()?;
    let address = host
        .incus()
        .instances()
        .unwrap_or_default()
        .into_iter()
        .find(|instance| instance.name == CONTAINER)
        .and_then(|instance| instance.ipv4)
        .filter(|address| !address.is_empty())
        .unwrap_or_else(|| "-".to_string());
    Ok(rows(parse(&raw, &skip), &skip, &address))
}

/// The state of an app from its containers.
fn state(project: &Project) -> &'static str {
    if project.total == 0 {
        "stopped"
    } else if project.running == project.total {
        "running"
    } else if project.running > 0 {
        "partial"
    } else if project.created {
        "created"
    } else {
        "exited"
    }
}

/// `web` for a stack or an app with the marker of the web interface, `recipe` for a recipe or a legacy folder, else `other`.
fn managed(facts: &Facts, name: &str) -> &'static str {
    let folders = &facts.folders;
    if folders.stacks.contains(name) || folders.webui.contains(name) {
        "web"
    } else if folders.recipes.contains(name) || folders.legacy.contains(name) {
        "recipe"
    } else {
        "other"
    }
}

/// What the compose files say: `invalid`, `new`, `same`, `changed`, or `-` when it is not known.
fn files(facts: &Facts, name: &str, project: &Project) -> &'static str {
    match facts.verdicts.get(name) {
        None | Some(Verdict::Unknown) if project.total > 0 => "-",
        Some(Verdict::Invalid) => "invalid",
        Some(Verdict::Hashes) if project.total > 0 => hashes_say(facts, name, project),
        Some(_) => "new",
        None => "-",
    }
}

fn hashes_say(facts: &Facts, name: &str, project: &Project) -> &'static str {
    let mut answer = "same";
    for (service, running_hash) in &project.services {
        if running_hash.is_empty() {
            return "-";
        }
        let wanted = facts.hashes.get(&(name.to_string(), service.clone()));
        if wanted.is_some_and(|wanted| wanted != running_hash) {
            answer = "changed";
        }
    }
    answer
}

/// The rows, sorted by name as `sort -k1,1` does in the C locale.
fn rows(mut facts: Facts, skip: &str, address: &str) -> String {
    for name in &facts.folders.compose {
        if is_app_name(name) && name != skip {
            facts.projects.entry(name.clone()).or_default();
        }
    }
    let mut lines: Vec<(String, String)> = Vec::new();
    for (key, project) in &facts.projects {
        let unmanaged = key.strip_prefix("u:");
        if unmanaged.is_some_and(|name| facts.projects.contains_key(name)) {
            continue;
        }
        let (name, parent, kind, update, file_state) = match unmanaged {
            Some(name) => (name, "-", "unmanaged", "-", "-"),
            None => (
                key.as_str(),
                key.as_str(),
                managed(&facts, key),
                "-",
                files(&facts, key, project),
            ),
        };
        let mut images = project.images.clone();
        images.sort();
        let image_list = if images.is_empty() {
            "-".to_string()
        } else {
            images.join(",")
        };
        let line = [
            name,
            "\t",
            CONTAINER,
            "\t",
            parent,
            "\t",
            state(project),
            "\t",
            &project.running.to_string(),
            "/",
            &project.total.to_string(),
            "\t",
            &port_list(&project.ports),
            "\t",
            address,
            "\t",
            &image_list,
            "\t",
            kind,
            "\t",
            update,
            "\t",
            file_state,
            "\n",
        ]
        .concat();
        lines.push((name.to_string(), line));
    }
    lines.sort_by(|left, right| left.0.cmp(&right.0));
    lines.into_iter().map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(raw: &str, skip: &str) -> String {
        rows(parse(raw, skip), skip, "10.0.0.5")
    }

    #[test]
    fn a_container_without_a_project_is_unmanaged_unless_an_app_has_its_name() {
        let raw = "\trunning\t\tpihole:1\t\t\tpihole\t\n\trunning\t\tbusybox\t\t\tweb\t\nweb\trunning\t\tnginx\th\tweb\tweb-1\tFalse\n";
        let text = made(raw, "");
        assert_eq!(
            text,
            "pihole\tdocker\t-\trunning\t1/1\t-\t10.0.0.5\tpihole:1\tunmanaged\t-\t-\nweb\tdocker\tweb\trunning\t1/1\t-\t10.0.0.5\tnginx\tother\t-\t-\n"
        );
    }

    #[test]
    fn the_files_say_new_changed_or_nothing_when_a_hash_is_missing() {
        let raw = "web\trunning\t\tnginx\th1\tweb\tweb-1\tFalse\n__HS_MARKER_FILES__\nweb\tweb\th2\nnew\tinvalid\nlater\tunknown\n__HS_MARKER_STACKS__\n/shares/apps/stacks/later/docker-compose.yml\n";
        let text = made(raw, "");
        assert!(
            text.contains(
                "web\tdocker\tweb\trunning\t1/1\t-\t10.0.0.5\tnginx\tother\t-\tchanged\n"
            )
        );
        assert!(text.contains("later\tdocker\tlater\tstopped\t0/0\t-\t10.0.0.5\t-\tweb\t-\tnew\n"));
    }

    #[test]
    fn the_manager_project_is_left_out() {
        let raw = "arcane\trunning\t\tarcane\th\tarcane\ta-1\tFalse\n";
        assert_eq!(made(raw, "arcane"), "");
    }
}
