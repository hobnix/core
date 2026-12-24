//! What the shell of `apps_script.rs` prints, split into what it says: the containers of `docker ps`, the folders of the apps and the state of
//! the compose files. The awk of `apps()` in scripts/docker.sh made into code; `apps.rs` makes the rows of it.

use super::rows::{is_app_name, published_ports};
use std::collections::{BTreeMap, BTreeSet};

/// The containers of one compose project (or of one container that has none).
#[derive(Default)]
pub(super) struct Project {
    pub(super) total: usize,
    pub(super) running: usize,
    pub(super) created: bool,
    pub(super) ports: Vec<String>,
    pub(super) images: Vec<String>,
    /// service and config hash of each container that is not a one-off run
    pub(super) services: Vec<(String, String)>,
}

/// What the folders say about the apps.
#[derive(Default)]
pub(super) struct Folders {
    pub(super) webui: BTreeSet<String>,
    pub(super) legacy: BTreeSet<String>,
    pub(super) compose: BTreeSet<String>,
    pub(super) stacks: BTreeSet<String>,
    pub(super) recipes: BTreeSet<String>,
}

/// What `docker compose` said of the files of one app.
#[derive(PartialEq, Eq)]
pub(super) enum Verdict {
    Invalid,
    Unknown,
    Hashes,
}

/// Everything the script printed.
#[derive(Default)]
pub(super) struct Facts {
    pub(super) projects: BTreeMap<String, Project>,
    pub(super) folders: Folders,
    pub(super) verdicts: BTreeMap<String, Verdict>,
    /// the hash of each service of each app: (app, service) to hash
    pub(super) hashes: BTreeMap<(String, String), String>,
}

#[derive(Clone, Copy)]
enum Phase {
    Ps,
    Webui,
    Dir,
    Compose,
    Stacks,
    Recipes,
    RecipeCompose,
    Files,
}

fn marker(line: &str) -> Option<Phase> {
    Some(match line {
        "__HS_MARKER_WEBUI__" => Phase::Webui,
        "__HS_MARKER_DIR__" => Phase::Dir,
        "__HS_MARKER_COMPOSE__" => Phase::Compose,
        "__HS_MARKER_STACKS__" => Phase::Stacks,
        "__HS_MARKER_RECIPES__" => Phase::Recipes,
        "__HS_MARKER_RECIPECOMPOSE__" => Phase::RecipeCompose,
        "__HS_MARKER_FILES__" => Phase::Files,
        _ => return None,
    })
}

/// Read the whole text. `skip` is the project of the manager, which is no app.
pub(super) fn parse(raw: &str, skip: &str) -> Facts {
    let mut facts = Facts::default();
    let mut phase = Phase::Ps;
    for line in raw.lines() {
        if let Some(next) = marker(line) {
            phase = next;
            continue;
        }
        match phase {
            Phase::Ps => container(&mut facts, line, skip),
            Phase::Files => file_line(&mut facts, line),
            Phase::Webui
            | Phase::Dir
            | Phase::Compose
            | Phase::Stacks
            | Phase::Recipes
            | Phase::RecipeCompose => {
                folder_line(&mut facts.folders, phase, line);
            }
        }
    }
    facts
}

/// One line of `docker ps`: project, state, ports, image, config hash, service, name, one-off.
fn container(facts: &mut Facts, line: &str, skip: &str) {
    let fields: Vec<&str> = line.split('\t').collect();
    if fields.len() < 3 {
        return;
    }
    let field = |index: usize| fields.get(index).copied().unwrap_or_default();
    // a container without a compose project is listed by its name, under the key `u:<name>`
    let unmanaged = field(0).is_empty() && fields.len() >= 7 && !field(6).is_empty();
    let key = if unmanaged {
        ["u:", field(6)].concat()
    } else {
        field(0).to_string()
    };
    if !unmanaged && (!is_app_name(&key) || key == skip) {
        return;
    }
    let project = facts.projects.entry(key).or_default();
    project.total += 1;
    if field(7) != "True" {
        project
            .services
            .push((field(5).to_string(), field(4).to_string()));
    }
    match field(1) {
        "running" => project.running += 1,
        "created" => project.created = true,
        _ => {}
    }
    for port in published_ports(field(2)) {
        if !project.ports.iter().any(|known| known == port) {
            project.ports.push(port.to_string());
        }
    }
    let image = field(3);
    if !image.is_empty() && !project.images.iter().any(|known| known == image) {
        project.images.push(image.to_string());
    }
}

/// `app<TAB>invalid|unknown`, or `app<TAB>service<TAB>hash`.
fn file_line(facts: &mut Facts, line: &str) {
    let fields: Vec<&str> = line.split('\t').collect();
    let field = |index: usize| fields.get(index).copied().unwrap_or_default();
    let app = field(0);
    match field(1) {
        "invalid" => {
            facts.verdicts.insert(app.to_string(), Verdict::Invalid);
        }
        "unknown" => {
            facts.verdicts.insert(app.to_string(), Verdict::Unknown);
        }
        service if fields.len() >= 3 && !service.is_empty() && !field(2).is_empty() => {
            facts
                .verdicts
                .entry(app.to_string())
                .or_insert(Verdict::Hashes);
            facts
                .hashes
                .insert((app.to_string(), service.to_string()), field(2).to_string());
        }
        _ => {}
    }
}

/// One path printed by `ls`; the position of the words says what it is.
fn folder_line(folders: &mut Folders, phase: Phase, line: &str) {
    let parts: Vec<&str> = line.split('/').collect();
    let named = |index: usize| parts.get(index).copied().unwrap_or_default().to_string();
    match (phase, parts.len()) {
        (Phase::Webui, count)
            if count >= 5 && is_under(&parts, "opt") && parts.get(4) == Some(&".hs-webui") =>
        {
            folders.webui.insert(named(3));
        }
        (Phase::Dir, count) if count >= 4 && is_under(&parts, "opt") && !named(3).is_empty() => {
            folders.legacy.insert(named(3));
        }
        (Phase::Compose, 5)
            if is_under(&parts, "opt") && parts.get(4) == Some(&"docker-compose.yml") =>
        {
            folders.compose.insert(named(3));
        }
        (Phase::Stacks | Phase::RecipeCompose, 6)
            if is_under(&parts, "shares") && parts.get(5) == Some(&"docker-compose.yml") =>
        {
            folders.compose.insert(named(4));
            if matches!(phase, Phase::Stacks) {
                folders.stacks.insert(named(4));
            }
        }
        (Phase::Recipes, count)
            if count >= 5
                && is_under(&parts, "shares")
                && parts.get(3) == Some(&"recipes")
                && !named(4).is_empty() =>
        {
            folders.recipes.insert(named(4));
        }
        _ => {}
    }
}

/// `/<root>/apps/...`: the second word is the root and the third is `apps`.
fn is_under(parts: &[&str], root: &str) -> bool {
    parts.get(1) == Some(&root) && parts.get(2) == Some(&"apps")
}
