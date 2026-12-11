//! `hobnixd web-values` (#1429 step 4): root writes the start file of the web role before the unit starts (`ExecStartPre=+` in
//! web-units.nix), because the web role cannot read `/var/lib/hs`, `/etc/hs` or `/etc/nixos` (ADR 0037 rule 12). The file holds runtime
//! settings and names only, never a secret. The path unit `hobnix-web-values` restarts the web role when one of the settings changes.
//! Files are read with std as web-serve.py reads them today (`runtime_setting`, `local_domain`); no program is started.

use super::config::StartValues;
use crate::journal::Journal;
use hobnix_core::log::Level;
use hobnix_core::system;
use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The settings folder when neither `HS_SETTINGS_DIR` nor `HS_STATE_DIR` is set (scripts/lib/setting.sh).
const STATE_DIR: &str = "/var/lib/hs";

/// machine.toml when `HS_MACHINE_FILE` is not set.
const MACHINE_FILE: &str = "/etc/nixos/machine.toml";

/// The site name Nix writes, when `HS_SITE_NAME_FILE` is not set.
const SITE_NAME_FILE: &str = "/etc/hs/site-name";

/// The runtime folder of the unit when systemd gives no `RUNTIME_DIRECTORY`.
const RUNTIME_DIR: &str = "/run/hobnix-web";

/// The start file in the runtime folder (`HS_WEB_START_FILE` of the web role).
const START_NAME: &str = "start.json";

/// root reads and writes, the group of the web role reads.
const START_MODE: u32 = 0o640;

/// The most of a settings file, machine.toml or the site name that is read.
const READ_LIMIT: u64 = 1 << 20;

/// The exit code when the file cannot be written (the unit does not start then).
const EXIT_FAILED: u8 = 1;

/// The settings the start file carries, by their names in `/var/lib/hs/settings` (`setting_path`).
const HOST_NAME: &str = "hostName";
const ALLOWED_HOSTS: &str = "webAllowedHosts";
const RUST_ROUTES: &str = "webRustRoutes";

/// The value of `webRustRoutes` that names no group: Python serves every route (the way back; empty means the shipped list).
const NO_ROUTES: &str = "none";

/// Where the values are read and the file is written.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Places {
    /// `/var/lib/hs/settings` (`HS_SETTINGS_DIR`, else `HS_STATE_DIR/settings`).
    settings: PathBuf,
    /// machine.toml (`HS_MACHINE_FILE`).
    machine_file: PathBuf,
    /// The site name (`HS_SITE_NAME_FILE`).
    site_name_file: PathBuf,
    /// The unit's runtime folder (`RUNTIME_DIRECTORY`); its group is the group of the web role.
    runtime_dir: PathBuf,
    /// The route groups when `webRustRoutes` is not set (`HS_WEB_RUST_ROUTES_DEFAULT`, web-units.nix: `skeleton` where hobnixd runs).
    default_routes: String,
}

impl Places {
    /// The places from the environment through `var`, with the knobs web-serve.py has.
    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Places {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let state = set("HS_STATE_DIR").unwrap_or_else(|| STATE_DIR.to_string());
        Places {
            settings: set("HS_SETTINGS_DIR")
                .map_or_else(|| Path::new(&state).join("settings"), PathBuf::from),
            machine_file: PathBuf::from(
                set("HS_MACHINE_FILE").unwrap_or_else(|| MACHINE_FILE.to_string()),
            ),
            site_name_file: PathBuf::from(
                set("HS_SITE_NAME_FILE").unwrap_or_else(|| SITE_NAME_FILE.to_string()),
            ),
            runtime_dir: PathBuf::from(
                set("RUNTIME_DIRECTORY").unwrap_or_else(|| RUNTIME_DIR.to_string()),
            ),
            default_routes: set("HS_WEB_RUST_ROUTES_DEFAULT").unwrap_or_default(),
        }
    }
}

/// Writes the start file; gives the exit code.
pub fn run(journal: Journal) -> u8 {
    let places = Places::from_vars(|name| std::env::var(name).ok());
    let values = gather(&places, system::host_name().unwrap_or_default());
    match write(&places.runtime_dir, &values) {
        Ok(path) => {
            journal.write(
                Level::Info,
                "start_file_written",
                &[
                    ("path", &path.display().to_string()),
                    ("rust_routes", &shown(&values.rust_routes.join(","))),
                    ("local_domain", &shown(&values.local_domain)),
                ],
            );
            0
        }
        Err(error) => {
            let path = places.runtime_dir.join(START_NAME).display().to_string();
            journal.write(
                Level::Error,
                "start_file_failed",
                &[("path", &path), ("error", &error.to_string())],
            );
            EXIT_FAILED
        }
    }
}

/// `-` for an empty value in a journal line.
fn shown(value: &str) -> String {
    if value.is_empty() {
        "-".to_string()
    } else {
        value.to_string()
    }
}

/// The values of the start file; `machine_name` is the kernel's host name as root sees it.
fn gather(places: &Places, machine_name: String) -> StartValues {
    let setting = |key: &str| runtime_setting(&places.settings, key);
    let mut routes = setting(RUST_ROUTES);
    if routes.is_empty() {
        // an empty setting has no file (setting_set removes it): the shipped list applies
        routes.clone_from(&places.default_routes);
    } else if routes.trim() == NO_ROUTES {
        routes.clear();
    }
    StartValues {
        host_name: setting(HOST_NAME),
        machine_name,
        allowed_hosts: setting(ALLOWED_HOSTS),
        local_domain: local_domain(&places.machine_file, &places.site_name_file),
        rust_routes: routes
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
    }
}

/// The text of a file, at most [`READ_LIMIT`] bytes; None when it cannot be read.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(READ_LIMIT).read_to_end(&mut bytes))
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A runtime setting as `runtime_setting` of `scripts/hs_ext.py` reads it: the first line of its file without the white space around it,
/// empty when the file is missing.
fn runtime_setting(settings: &Path, key: &str) -> String {
    read_text(&settings.join(key))
        .and_then(|text| {
            text.split(['\n', '\r'])
                .next()
                .map(|line| line.trim().to_string())
        })
        .unwrap_or_default()
}

/// The part of machine.toml that is read.
#[derive(Debug, Deserialize)]
struct Machine {
    /// The Active Directory domain.
    #[serde(rename = "adDomain")]
    ad_domain: Option<AdDomain>,
}

/// `adDomain` of machine.toml.
#[derive(Debug, Deserialize)]
struct AdDomain {
    /// The realm, as `adDomain.realm`.
    #[serde(default)]
    realm: String,
}

/// `<site>.<realm>` of the gateway in lower case, or empty: `local_domain()` of web-serve.py (and scripts/lib/localdomain.sh).
fn local_domain(machine_file: &Path, site_name_file: &Path) -> String {
    let Some(realm) = read_text(machine_file)
        .and_then(|text| toml::from_str::<Machine>(&text).ok())
        .and_then(|machine| machine.ad_domain)
        .map(|ad| ad.realm.trim().to_lowercase())
    else {
        return String::new();
    };
    let Some(site) = read_text(site_name_file).map(|text| text.trim().to_lowercase()) else {
        return String::new();
    };
    if realm.is_empty() || !is_site_name(&site) {
        return String::new();
    }
    format!("{site}.{realm}")
}

/// `[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?`, the whole name.
fn is_site_name(site: &str) -> bool {
    let bytes = site.as_bytes();
    let allowed = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-';
    (1..=32).contains(&bytes.len())
        && bytes.iter().all(allowed)
        && bytes.first() != Some(&b'-')
        && bytes.last() != Some(&b'-')
}

/// Writes `values` to `<runtime_dir>/start.json` through a new file and a rename, mode 0640, with the group of the runtime folder
/// (systemd gives it the unit's `Group=`, the web role's group); gives the path.
fn write(runtime_dir: &Path, values: &StartValues) -> io::Result<PathBuf> {
    let group = fs::metadata(runtime_dir)?.gid();
    let path = runtime_dir.join(START_NAME);
    let new = runtime_dir.join(format!(".{START_NAME}.new"));
    // a file left by a run that stopped halfway
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut text = serde_json::to_vec(values).map_err(io::Error::other)?;
    text.push(b'\n');
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(START_MODE)
        .open(&new)?;
    std::os::unix::fs::fchown(&file, None, Some(group))?;
    file.set_permissions(fs::Permissions::from_mode(START_MODE))?;
    file.write_all(&text)?;
    file.sync_all()?;
    fs::rename(&new, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::config::{Start, read_start};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir()
                .join(format!("hobnix-web-values-{name}-{}", std::process::id()));
            fs::remove_dir_all(&dir).unwrap_or_default();
            fs::create_dir_all(dir.join("settings")).unwrap();
            fs::create_dir_all(dir.join("run")).unwrap();
            Folder(dir)
        }

        fn places(&self) -> Places {
            let path = |name: &str| self.0.join(name).display().to_string();
            let table = [
                ("HS_SETTINGS_DIR", path("settings")),
                ("HS_MACHINE_FILE", path("machine.toml")),
                ("HS_SITE_NAME_FILE", path("site-name")),
                ("RUNTIME_DIRECTORY", path("run")),
            ];
            Places::from_vars(|name| {
                table
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.clone())
            })
        }

        fn put(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap_or_default();
        }
    }

    #[test]
    fn the_places_default_to_the_server_paths() {
        let places = Places::from_vars(|_| None);
        assert_eq!(places.settings, Path::new("/var/lib/hs/settings"));
        assert_eq!(places.machine_file, Path::new(MACHINE_FILE));
        assert_eq!(places.site_name_file, Path::new(SITE_NAME_FILE));
        assert_eq!(places.runtime_dir, Path::new(RUNTIME_DIR));
        let state =
            Places::from_vars(|name| (name == "HS_STATE_DIR").then(|| "/srv/hs".to_string()));
        assert_eq!(state.settings, Path::new("/srv/hs/settings"));
        assert_eq!(places.default_routes, "");
    }

    #[test]
    fn the_shipped_list_applies_while_the_setting_is_not_set() {
        let folder = Folder::new("default");
        let mut places = folder.places();
        places.default_routes = "skeleton".to_string();
        assert_eq!(gather(&places, String::new()).rust_routes, ["skeleton"]);
        folder.put("settings/webRustRoutes", "skeleton,signin\n");
        assert_eq!(
            gather(&places, String::new()).rust_routes,
            ["skeleton", "signin"]
        );
        folder.put("settings/webRustRoutes", "none\n");
        assert!(gather(&places, String::new()).rust_routes.is_empty());
    }

    #[test]
    fn the_settings_and_the_local_domain_reach_the_file_the_web_role_reads() {
        let folder = Folder::new("full");
        folder.put("settings/hostName", "  HomeBox \nsecond line\n");
        folder.put("settings/webAllowedHosts", "nas.example.org,files.lan\n");
        folder.put("settings/webRustRoutes", "skeleton\n");
        folder.put("settings/notifyToken", "secret");
        folder.put(
            "machine.toml",
            "hostName = \"x\"\n[adDomain]\nrealm = \" AD.Home.LAN \"\nworkgroup = \"HOME\"\n",
        );
        folder.put("site-name", "Main\n");
        let places = folder.places();
        let path = write(&places.runtime_dir, &gather(&places, "nixos".to_string())).unwrap();
        assert_eq!(path, places.runtime_dir.join("start.json"));
        let Start::Read(values) = read_start(&path).unwrap() else {
            panic!("no start file");
        };
        assert_eq!(values.host_name, "HomeBox");
        assert_eq!(values.machine_name, "nixos");
        assert_eq!(values.allowed_hosts, "nas.example.org,files.lan");
        assert_eq!(values.local_domain, "main.ad.home.lan");
        assert_eq!(values.rust_routes, ["skeleton"]);
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("secret"));
        let meta = fs::metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o640);
        assert_eq!(meta.gid(), fs::metadata(&places.runtime_dir).unwrap().gid());
        assert!(!places.runtime_dir.join(".start.json.new").exists());
    }

    #[test]
    fn missing_settings_give_empty_values_and_a_second_run_replaces_the_file() {
        let folder = Folder::new("empty");
        let places = folder.places();
        folder.put("run/.start.json.new", "half");
        let path = write(&places.runtime_dir, &gather(&places, String::new())).unwrap();
        assert_eq!(
            read_start(&path).unwrap(),
            Start::Read(StartValues::default())
        );
        folder.put("settings/webRustRoutes", "skeleton, signin,\n");
        write(&places.runtime_dir, &gather(&places, String::new())).unwrap();
        assert_eq!(
            read_start(&path).unwrap().values().rust_routes,
            ["skeleton", "signin"]
        );
    }

    #[test]
    fn the_local_domain_needs_a_realm_and_a_good_site_name() {
        let folder = Folder::new("domain");
        let places = folder.places();
        let domain = || local_domain(&places.machine_file, &places.site_name_file);
        folder.put("site-name", "main");
        assert_eq!(domain(), "", "no machine.toml");
        folder.put("machine.toml", "hostName = \"x\"\n");
        assert_eq!(domain(), "", "no adDomain");
        folder.put("machine.toml", "[adDomain]\nrealm = \"\"\n");
        assert_eq!(domain(), "", "an empty realm");
        folder.put("machine.toml", "[adDomain\nrealm = \"x.lan\"\n");
        assert_eq!(domain(), "", "machine.toml that is no TOML");
        folder.put("machine.toml", "adDomain = { realm = \"X.LAN\" }\n");
        assert_eq!(domain(), "main.x.lan");
        for site in ["", "-main", "main-", "ma.in", "a".repeat(33).as_str()] {
            folder.put("site-name", site);
            assert_eq!(domain(), "", "site {site:?}");
        }
        for site in ["a", "a-1", "a".repeat(32).as_str()] {
            folder.put("site-name", site);
            assert_eq!(domain(), format!("{site}.x.lan"));
        }
    }
}
