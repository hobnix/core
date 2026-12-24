//! The commands run inside the container `docker` and the awk and sort of scripts/docker.sh made into code: what `docker ps` prints becomes the
//! lines of `--list` (apps) and `--containers`.

use std::collections::{BTreeMap, BTreeSet};

/// `docker ps -a` with the project, the state and the ports of each container.
pub(super) const PS_APPS: [&str; 5] = [
    "docker",
    "ps",
    "-a",
    "--format",
    r#"{{.Label "com.docker.compose.project"}}\t{{.State}}\t{{.Ports}}"#,
];

/// `docker ps -a` with the name, the project and the state of each container.
pub(super) const PS_CONTAINERS: [&str; 5] = [
    "docker",
    "ps",
    "-a",
    "--format",
    r#"{{.Names}}\t{{.Label "com.docker.compose.project"}}\t{{.State}}"#,
];

/// The compose files of the apps on disk: the legacy folder and the share of the apps (stacks, recipes).
pub(super) const KEPT_APPS: [&str; 3] = [
    "sh",
    "-c",
    "ls -d /opt/apps/*/docker-compose.yml /shares/apps/stacks/*/docker-compose.yml /shares/apps/recipes/*/docker-compose.yml 2>/dev/null || true",
];

/// `^[a-z0-9][a-z0-9_-]*$`: a compose project that is an app.
pub(super) fn is_app_name(name: &str) -> bool {
    let mut characters = name.chars();
    matches!(characters.next(), Some('a'..='z' | '0'..='9'))
        && characters.all(|character| matches!(character, 'a'..='z' | '0'..='9' | '_' | '-'))
}

/// The apps whose folder holds a compose file, in the order the listing gives them: the awk of `kept_apps`.
pub(super) fn kept_names(listing: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    for line in listing.lines() {
        let parts: Vec<&str> = line.split('/').collect();
        let (["", "opt", "apps", name, _] | ["", "shares", "apps", "stacks" | "recipes", name, _]) =
            parts.as_slice()
        else {
            continue;
        };
        if is_app_name(name) && seen.insert((*name).to_string()) {
            names.push((*name).to_string());
        }
    }
    names
}

/// The ports a container publishes: every `:<digits>->` of the text, as the text of the digits.
pub(super) fn published_ports(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut ports = Vec::new();
    let mut from = 0;
    while let Some(offset) = bytes
        .get(from..)
        .and_then(|rest| rest.iter().position(|&byte| byte == b':'))
    {
        let colon = from + offset;
        let digits = bytes.get(colon + 1..).map_or(0, |rest| {
            rest.iter().take_while(|byte| byte.is_ascii_digit()).count()
        });
        let after = colon + 1 + digits;
        if digits > 0 && bytes.get(after..after + 2) == Some(b"->") {
            if let Some(port) = text.get(colon + 1..after) {
                ports.push(port);
            }
            from = after + 2;
        } else {
            from = colon + 1;
        }
    }
    ports
}

/// What `$1 !~ /^[a-z0-9][a-z0-9_-]*$/ || $1 == skip` lets through, with the state and the ports.
struct App {
    state: String,
    ports: Vec<String>,
}

/// The apps of the `docker ps` text: state and ports by project, the manager and what is no project left out.
fn collect(raw: &str, skip: &str) -> BTreeMap<String, App> {
    let mut found: BTreeMap<String, App> = BTreeMap::new();
    for line in raw.lines() {
        let mut fields = line.split('\t');
        let project = fields.next().unwrap_or_default();
        let state = fields.next().unwrap_or_default();
        let published = fields.next().unwrap_or_default();
        if !is_app_name(project) || project == skip {
            continue;
        }
        let app = found.entry(project.to_string()).or_insert_with(|| App {
            state: state.to_string(),
            ports: Vec::new(),
        });
        if state == "running" {
            app.state = "running".to_string();
        }
        for port in published_ports(published) {
            // the awk keys a port by its text: 080 and 80 are two entries
            if !app.ports.iter().any(|known| known == port) {
                app.ports.push(port.to_string());
            }
        }
    }
    found
}

/// The ports as numbers in ascending order, comma separated; `-` for none.
pub(super) fn port_list(ports: &[String]) -> String {
    let mut numbers: Vec<u64> = ports
        .iter()
        .map(|port| port.parse::<u64>().unwrap_or(u64::MAX))
        .collect();
    numbers.sort_unstable();
    let shown: Vec<String> = numbers.iter().map(u64::to_string).collect();
    if shown.is_empty() {
        "-".to_string()
    } else {
        shown.join(",")
    }
}

/// The lines of `--list`: one per app, `name<TAB>docker<TAB>name<TAB>state<TAB>ports`, sorted by name. An app with a folder and no container is `stopped`.
pub(super) fn apps(raw: &str, skip: &str, kept: &[String]) -> String {
    let mut found = collect(raw, skip);
    for name in kept {
        if name != skip && !found.contains_key(name) {
            found.insert(
                name.clone(),
                App {
                    state: "stopped".to_string(),
                    ports: Vec::new(),
                },
            );
        }
    }
    let mut lines = String::new();
    for (name, app) in &found {
        let ports = port_list(&app.ports);
        lines.push_str(
            &[
                name,
                "\tdocker\t",
                name,
                "\t",
                &app.state,
                "\t",
                &ports,
                "\n",
            ]
            .concat(),
        );
    }
    lines
}

/// The lines of `--containers`: `name<TAB>project<TAB>state`, `-` for an empty one, sorted by name.
pub(super) fn containers(raw: &str) -> String {
    let mut lines: Vec<(String, String)> = Vec::new();
    for line in raw.lines() {
        let mut fields = line.split('\t');
        let name = fields.next().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let dash = |text: Option<&str>| match text {
            None | Some("") => "-".to_string(),
            Some(value) => value.to_string(),
        };
        let row = format!("{name}\t{}\t{}\n", dash(fields.next()), dash(fields.next()));
        lines.push((name.to_string(), row));
    }
    lines.sort();
    lines.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_are_the_digits_between_a_colon_and_an_arrow() {
        assert_eq!(
            published_ports("0.0.0.0:8080->80/tcp, :::8080->80/tcp, 5432/tcp"),
            vec!["8080", "8080"]
        );
        assert!(published_ports("0.0.0.0:8000-8010->8000-8010/tcp").is_empty());
        assert!(published_ports("::->").is_empty());
    }

    #[test]
    fn an_app_is_running_when_any_container_runs_and_its_ports_are_sorted_once() {
        let raw = "web\texited\t0.0.0.0:9->1/tcp\nweb\trunning\t0.0.0.0:80->1/tcp, 0.0.0.0:9->1/tcp\n\tx\t\nBad\trunning\t\n";
        assert_eq!(apps(raw, "", &[]), "web\tdocker\tweb\trunning\t9,80\n");
    }

    #[test]
    fn a_folder_without_containers_is_stopped_and_the_manager_is_left_out() {
        let raw = "arcane\trunning\t\n";
        let kept = vec!["arcane".to_string(), "old".to_string()];
        assert_eq!(apps(raw, "arcane", &kept), "old\tdocker\told\tstopped\t-\n");
    }

    #[test]
    fn kept_names_come_from_the_known_folders_only_and_once() {
        let listing = "/opt/apps/a/docker-compose.yml\n/shares/apps/stacks/b/docker-compose.yml\n/shares/apps/recipes/a/docker-compose.yml\n/shares/apps/x/c/docker-compose.yml\n/opt/apps/Bad/docker-compose.yml\n";
        assert_eq!(kept_names(listing), vec!["a", "b"]);
    }

    #[test]
    fn containers_have_dashes_and_are_sorted_by_name() {
        assert_eq!(
            containers("z\tp\trunning\na\t\t\n\t\t\n"),
            "a\t-\t-\nz\tp\trunning\n"
        );
    }
}
