//! Which capabilities are on, as `capability_on` of scripts/lib/capability.sh answers it (docs/PLAN-modular-core.md, step 3).
//!
//! Off wins: the name is in `capabilities-off` of the state folder. Otherwise it is on when it is in the capabilities file
//! (`/etc/hs/capabilities`, written by Nix), in `capabilities-on` of the state folder, or when a runtime setting that implies it
//! (`capabilities.tsv`, the core file and the overlay of installed packages) has a value that is not empty, `false` or `0`.
//! A setting is read as `setting_get` of scripts/lib/setting.sh does: its own file, else the old `/etc/hs` file with `on`/`off`.

use crate::system::Config;
use std::path::{Path, PathBuf};

const DEFAULT_STATE_DIR: &str = "/var/lib/hs";
const DEFAULT_ETC_DIR: &str = "/etc/hs";
const DEFAULT_CAPABILITIES_FILE: &str = "/etc/hs/capabilities";

/// The places a capability is looked up in, taken from the environment as the shell scripts take them.
#[derive(Debug, Clone)]
pub struct Capabilities {
    state_dir: PathBuf,
    etc_dir: PathBuf,
    settings_dir: PathBuf,
    nix_file: PathBuf,
    tsv_files: Vec<PathBuf>,
}

fn folder(config: &Config, name: &str, default: &str) -> PathBuf {
    PathBuf::from(config.filled(name).unwrap_or(default))
}

impl Capabilities {
    /// Reads the knobs: `HS_STATE_DIR`, `HS_ETC_DIR`, `HS_SETTINGS_DIR`, `HS_CAPABILITIES_FILE`, `HS_CAPABILITIES_TSV` (else
    /// `lib/capabilities.tsv` of `HS_SCRIPTS`) and `HS_CAPABILITIES_TSV_OVERLAY` (else `generated/capabilities.tsv` of the state folder).
    pub fn from_config(config: &Config) -> Capabilities {
        let state_dir = folder(config, "HS_STATE_DIR", DEFAULT_STATE_DIR);
        let core_tsv = config.filled("HS_CAPABILITIES_TSV").map_or_else(
            || {
                config
                    .scripts_folder()
                    .map(|folder| Path::new(folder).join("lib/capabilities.tsv"))
            },
            |path| Some(PathBuf::from(path)),
        );
        let overlay_tsv = config.filled("HS_CAPABILITIES_TSV_OVERLAY").map_or_else(
            || state_dir.join("generated/capabilities.tsv"),
            PathBuf::from,
        );
        Capabilities {
            etc_dir: folder(config, "HS_ETC_DIR", DEFAULT_ETC_DIR),
            settings_dir: config
                .filled("HS_SETTINGS_DIR")
                .map_or_else(|| state_dir.join("settings"), PathBuf::from),
            nix_file: folder(config, "HS_CAPABILITIES_FILE", DEFAULT_CAPABILITIES_FILE),
            tsv_files: core_tsv.into_iter().chain([overlay_tsv]).collect(),
            state_dir,
        }
    }

    /// True when the capability is on.
    pub fn is_on(&self, name: &str) -> bool {
        if lists(&self.state_dir.join("capabilities-off"), name) {
            return false;
        }
        lists(&self.nix_file, name)
            || lists(&self.state_dir.join("capabilities-on"), name)
            || self
                .implying_settings(name)
                .iter()
                .any(|setting| self.setting_switches_on(setting))
    }

    /// The settings that imply the capability, from every readable tsv.
    fn implying_settings(&self, name: &str) -> Vec<String> {
        let mut settings = Vec::new();
        for file in &self.tsv_files {
            let Ok(text) = std::fs::read_to_string(file) else {
                continue;
            };
            for line in text.lines() {
                let mut columns = line.split('\t');
                if columns.next() == Some(name) {
                    let implied = columns.next().unwrap_or_default();
                    settings.extend(
                        implied
                            .split([',', ' ', '\t', '\n'])
                            .filter(|word| !word.is_empty())
                            .map(str::to_string),
                    );
                }
            }
        }
        settings
    }

    fn setting_switches_on(&self, key: &str) -> bool {
        self.setting(key)
            .is_some_and(|value| !matches!(value.as_str(), "" | "false" | "0"))
    }

    /// `setting_get`: the first line of the setting's file, else of the old file in the etc folder (`on`/`off` read as true/false
    /// for two of them). `None` when neither can be read.
    fn setting(&self, key: &str) -> Option<String> {
        let own = match key {
            "notifyUrl" => self.state_dir.join("notify-url"),
            "heartbeatUrl" => self.state_dir.join("heartbeat-url"),
            _ => self.settings_dir.join(key),
        };
        if let Some(value) = first_line(&own) {
            return Some(value);
        }
        let legacy = match key {
            "language" => "language",
            "icons" => "icons",
            "loginMessage" => "login-message",
            "backupNewShares" => "backup-new-shares",
            "notifyUrl" => "notify-url",
            "heartbeatUrl" => "heartbeat-url",
            _ => return None,
        };
        let value = first_line(&self.etc_dir.join(legacy))?;
        Some(match (key, value.as_str()) {
            ("loginMessage" | "backupNewShares", "on") => "true".to_string(),
            ("loginMessage" | "backupNewShares", "off") => "false".to_string(),
            _ => value,
        })
    }
}

/// The first line of a file (empty for an empty file), `None` when it cannot be read.
fn first_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.lines().next().unwrap_or_default().to_string())
}

/// True when a line of the file is exactly `name` (`grep -qxF`).
fn lists(path: &Path, name: &str) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| text.lines().any(|line| line == name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path =
                std::env::temp_dir().join(format!("hobnix-cap-{}-{name}", std::process::id()));
            fs::remove_dir_all(&path).unwrap_or_default();
            fs::create_dir_all(&path).unwrap_or_default();
            Folder(path)
        }

        fn write(&self, relative: &str, text: &str) {
            let file = self.0.join(relative);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent).unwrap_or_default();
            }
            fs::write(file, text).unwrap_or_default();
        }

        fn capabilities(&self) -> Capabilities {
            let root = self.0.to_string_lossy().into_owned();
            let config = Config::from_variables([
                ("HS_STATE_DIR", format!("{root}/state")),
                ("HS_ETC_DIR", format!("{root}/etc")),
                ("HS_CAPABILITIES_FILE", format!("{root}/etc/capabilities")),
                ("HS_CAPABILITIES_TSV", format!("{root}/core.tsv")),
            ]);
            Capabilities::from_config(&config)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap_or_default();
        }
    }

    #[test]
    fn the_nix_file_and_the_on_overlay_switch_a_capability_on() {
        let folder = Folder::new("lists");
        folder.write("etc/capabilities", "backup\nad\n");
        folder.write("state/capabilities-on", "vps\n");
        let capabilities = folder.capabilities();
        assert!(capabilities.is_on("backup") && capabilities.is_on("vps"));
        assert!(!capabilities.is_on("dash") && !capabilities.is_on("back"));
    }

    #[test]
    fn the_off_overlay_wins_over_everything() {
        let folder = Folder::new("off");
        folder.write("etc/capabilities", "backup\n");
        folder.write("state/capabilities-off", "backup\n");
        assert!(!folder.capabilities().is_on("backup"));
    }

    #[test]
    fn a_setting_that_implies_it_switches_it_on_unless_false_empty_or_zero() {
        let folder = Folder::new("implied");
        folder.write(
            "core.tsv",
            "dashboard\tdashboard\tTitle\nvps\tvpsHost,proxyStatusUrl\tVPS\n",
        );
        folder.write("state/settings/dashboard", "false\n");
        folder.write("state/settings/proxyStatusUrl", "https://x\n");
        let capabilities = folder.capabilities();
        assert!(!capabilities.is_on("dashboard"));
        assert!(capabilities.is_on("vps"));
        folder.write("state/settings/dashboard", "0\n");
        assert!(!folder.capabilities().is_on("dashboard"));
        folder.write("state/settings/dashboard", "true\n");
        assert!(folder.capabilities().is_on("dashboard"));
    }

    #[test]
    fn the_old_etc_file_is_read_with_on_and_off_as_true_and_false() {
        let folder = Folder::new("legacy");
        folder.write("core.tsv", "motd\tloginMessage\tMOTD\n");
        folder.write("etc/login-message", "off\n");
        assert!(!folder.capabilities().is_on("motd"));
        folder.write("etc/login-message", "on\n");
        assert!(folder.capabilities().is_on("motd"));
    }
}
