//! `docker registries`: the registry logins of the apps in Docker as `hs sys docker registries` prints them (`--list` of
//! scripts/docker-registry-change.sh): `host<TAB>user<TAB>state<TAB>used_by`. The state is `ok` (the token file is there), `locked` (it is a link into a
//! vault that is closed) or `missing`; the apps that use a registry are those whose image names its host. Only the kind of the token file is looked at:
//! no token is ever read, so none can be printed. Read only.

use super::DockerLines;
use super::apps::app_lines;
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, Target};
use crate::secrets::VaultState;
use crate::system::{Host, TokenFile};

/// The operation `docker registries`.
pub(crate) struct DockerRegistries;

impl Read for DockerRegistries {
    type Input = NoInput;
    type Output = DockerLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker registries",
        summary: "The registry logins of the apps in Docker: host, user, state of the token and the apps that use it (never the token)",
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

/// `IFS=<TAB> read -r host user`: tabs at the start are skipped, a run of tabs is one separator, and the user is the rest without its trailing tabs.
fn login(line: &str) -> (&str, &str) {
    let line = line.trim_start_matches('\t');
    let (name, rest) = line.split_once('\t').unwrap_or((line, ""));
    (name, rest.trim_matches('\t'))
}

/// The apps whose images name the host (`<host>/...`), comma separated; `-` for none.
pub(super) fn used_by(apps: &str, registry: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for row in apps.lines() {
        let mut fields = row.split('\t');
        let name = fields.next().unwrap_or_default();
        let images = fields.nth(6).unwrap_or_default();
        let uses = images.split(',').any(|image| {
            let mut parts = image.split('/');
            parts.next() == Some(registry) && parts.next().is_some()
        });
        if uses {
            names.push(name);
        }
    }
    if names.is_empty() {
        "-".to_string()
    } else {
        names.join(",")
    }
}

/// `ok`, `locked` or `missing` (`secret_state` of scripts/lib/secret.sh); the vault is asked only for a link that leads nowhere.
fn token_state(host: &Host, registry: &str) -> Result<&'static str> {
    Ok(match host.docker_state().token_file(registry)? {
        TokenFile::Present => "ok",
        TokenFile::Dangling
            if VaultState::from_usage(&host.scripts().vault_usage()) == VaultState::Closed =>
        {
            "locked"
        }
        TokenFile::Dangling | TokenFile::Absent => "missing",
    })
}

/// The rows, sorted by line as `sort` does in the C locale.
fn rows(host: &Host) -> Result<String> {
    let mut lines = host.docker_state().registry_lines()?;
    lines.sort();
    let mut logins: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| login(line))
        .filter(|(name, _)| !name.is_empty())
        .collect();
    if logins.is_empty() {
        return Ok(String::new());
    }
    // the apps are asked once; no answer is no app
    let apps = app_lines(host).unwrap_or_default();
    let mut text = String::new();
    for (name, user) in logins.drain(..) {
        let user = if user.is_empty() { "-" } else { user };
        text.push_str(
            &[
                name,
                "\t",
                user,
                "\t",
                token_state(host, name)?,
                "\t",
                &used_by(&apps, name),
                "\n",
            ]
            .concat(),
        );
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_read_as_the_shell_reads_two_words_split_by_tabs() {
        assert_eq!(login("ghcr.io\twolf"), ("ghcr.io", "wolf"));
        assert_eq!(login("quay.io"), ("quay.io", ""));
        assert_eq!(login("\tlead\tuser"), ("lead", "user"));
        assert_eq!(login("many\t\ttabs\t"), ("many", "tabs"));
        assert_eq!(login("\t\t"), ("", ""));
    }

    #[test]
    fn an_app_uses_a_registry_when_an_image_starts_with_its_host_and_a_slash() {
        let apps = "paperless\tdocker\tp\trunning\t1/1\t-\t-\tghcr.io/me/app:1,nginx\tweb\t-\t-\nbare\tdocker\tb\trunning\t1/1\t-\t-\tghcr.io\tweb\t-\t-\n";
        assert_eq!(used_by(apps, "ghcr.io"), "paperless");
        assert_eq!(used_by(apps, "quay.io"), "-");
    }
}
