//! Where the files of the machine's settings are: the accessors of [`Config`] for the files that `hs` and the scripts read and write under the
//! checkout, the state folder and `/etc/hs`.

use super::{Config, DEFAULT_STATE_DIR, ITEMS_FILE};
use std::path::PathBuf;

impl Config {
    /// The copy of `machine.toml` that `hs rebuild` keeps after a good switch: `machine.toml.built` in `HS_STATE_DIR`, else in `/var/lib/hs`
    /// (scripts/pending-rebuild.sh).
    pub(crate) fn machine_built_file(&self) -> PathBuf {
        self.state_folder().join("machine.toml.built")
    }

    /// The files that may hold the options of the schema, the first that is there counts: `HS_ITEMS_FILE`, `config/items.gen.json` next to the
    /// scripts, and the one of the checkout beside `machine.toml` (the scripts run from a copy in the store that has no `config/` folder, as
    /// `find_schema` of scripts/schema-gen.py has it).
    pub(crate) fn items_files(&self) -> Vec<PathBuf> {
        let next_to_scripts = self
            .scripts_folder()
            .map(|folder| PathBuf::from(folder).join("..").join(ITEMS_FILE));
        let beside_machine = self
            .machine_file()
            .parent()
            .map(|folder| folder.join(ITEMS_FILE));
        self.filled("HS_ITEMS_FILE")
            .map(PathBuf::from)
            .into_iter()
            .chain(next_to_scripts)
            .chain(beside_machine)
            .collect()
    }

    /// The options of the installed capability packages, as `schema-gen.py overlay write` left them: `schema.overlay.json` in
    /// `HS_GENERATED_DIR`, else in `generated` of the state folder.
    pub(crate) fn schema_overlay_file(&self) -> PathBuf {
        self.filled("HS_GENERATED_DIR")
            .map_or_else(|| self.state_folder().join("generated"), PathBuf::from)
            .join("schema.overlay.json")
    }

    /// The folder `schema-gen.py overlay write` fills: `HS_GENERATED_DIR`, else `generated` of the state folder.
    pub(crate) fn generated_folder(&self) -> PathBuf {
        self.filled("HS_GENERATED_DIR")
            .map_or_else(|| self.state_folder().join("generated"), PathBuf::from)
    }

    /// `machine.toml.example` as `machine_example` of scripts/lib/machine.sh looks for it: the one `HS_MACHINE_EXAMPLE` names, else the one of
    /// the checkout the scripts are in, else the one beside machine.toml (the scripts run from a copy in the store that has none). The first
    /// is also the one that counts when the file is not there.
    pub(crate) fn machine_example_files(&self) -> (Option<PathBuf>, Option<PathBuf>, PathBuf) {
        let explicit = self.filled("HS_MACHINE_EXAMPLE").map(PathBuf::from);
        let in_checkout = self.scripts_folder().map(|folder| {
            PathBuf::from(folder)
                .join("..")
                .join("machine.toml.example")
        });
        let beside = self
            .machine_file()
            .parent()
            .map_or_else(PathBuf::new, PathBuf::from)
            .join("machine.toml.example");
        (explicit, in_checkout, beside)
    }

    /// The state folder: `HS_STATE_DIR`, else `/var/lib/hs`.
    pub(crate) fn state_folder(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_STATE_DIR").unwrap_or(DEFAULT_STATE_DIR))
    }

    /// The folder of the runtime settings: `HS_SETTINGS_DIR`, else `settings` in the state folder (`setting_dir` of scripts/lib/setting.sh).
    pub(crate) fn settings_folder(&self) -> PathBuf {
        self.filled("HS_SETTINGS_DIR")
            .map_or_else(|| self.state_folder().join("settings"), PathBuf::from)
    }

    /// The folder of the old settings files that Nix writes: `HS_ETC_DIR`, else `/etc/hs`.
    pub(crate) fn etc_folder(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_ETC_DIR").unwrap_or("/etc/hs"))
    }

    /// The tables of capabilities, which may not be there: the core table (`HS_CAPABILITIES_TSV`, else `lib/capabilities.tsv` of the scripts) and the
    /// one of the installed packages (`HS_CAPABILITIES_TSV_OVERLAY`, else `generated/capabilities.tsv` in the state folder).
    pub(crate) fn capability_tables(&self) -> Vec<PathBuf> {
        let core = self
            .script("HS_CAPABILITIES_TSV", "lib/capabilities.tsv")
            .map(PathBuf::from);
        let installed = self.filled("HS_CAPABILITIES_TSV_OVERLAY").map_or_else(
            || {
                self.state_folder()
                    .join("generated")
                    .join("capabilities.tsv")
            },
            PathBuf::from,
        );
        core.into_iter().chain(std::iter::once(installed)).collect()
    }

    /// The file of the capabilities the running system was built with: `HS_CAPABILITIES_FILE` if set and not empty, else `standard`
    /// (`capability_file` of scripts/lib/capability.sh).
    pub(crate) fn capabilities_file(&self, standard: &str) -> PathBuf {
        PathBuf::from(self.filled("HS_CAPABILITIES_FILE").unwrap_or(standard))
    }

    /// The Git checkout of the server: `HS_REPO`, else `/etc/nixos` (the test knob of scripts/system-updates.sh and scripts/release-channel.sh).
    pub(crate) fn repo_folder(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_REPO").unwrap_or("/etc/nixos"))
    }

    /// The table of the users, for the home folder and the group of the owner of the checkout: `HS_PASSWD_FILE`, else `/etc/passwd`.
    pub(crate) fn passwd_file(&self) -> PathBuf {
        PathBuf::from(self.filled("HS_PASSWD_FILE").unwrap_or("/etc/passwd"))
    }

    /// The stamp of the last rebuild: `last-rebuild-rev` in the state folder.
    pub(crate) fn rebuild_stamp_file(&self) -> PathBuf {
        self.state_folder().join("last-rebuild-rev")
    }

    /// How long the last good rebuild took: `last-rebuild-seconds` in the state folder (`rebuild_took` of scripts/lib/effect.sh).
    pub(crate) fn rebuild_seconds_file(&self) -> PathBuf {
        self.state_folder().join("last-rebuild-seconds")
    }

    /// The file with the name of the admin account (`admin_user` of scripts/lib/admin.sh): `HS_ADMIN_USER_FILE`, else `/etc/hs/admin-user`.
    pub(crate) fn admin_user_file(&self) -> PathBuf {
        PathBuf::from(
            self.filled("HS_ADMIN_USER_FILE")
                .unwrap_or("/etc/hs/admin-user"),
        )
    }

    /// The file Nix writes `siteName` to: `HS_SITE_NAME_FILE`, else `/etc/hs/site-name`.
    pub(crate) fn site_name_file(&self) -> PathBuf {
        PathBuf::from(
            self.filled("HS_SITE_NAME_FILE")
                .unwrap_or("/etc/hs/site-name"),
        )
    }

    /// The folders `hs config set timeZone` looks a zone up in, the first that is a folder counts: `HS_ZONEINFO`, else the three places of the
    /// script, and the last of them when none is one.
    pub(crate) fn zoneinfo_folders(&self) -> Vec<PathBuf> {
        match self.filled("HS_ZONEINFO") {
            Some(folder) => vec![PathBuf::from(folder)],
            None => [
                "/etc/zoneinfo",
                "/run/current-system/sw/share/zoneinfo",
                "/usr/share/zoneinfo",
            ]
            .map(PathBuf::from)
            .to_vec(),
        }
    }

    /// The folder of the changelog entries: `HS_CHANGELOG_DIR` (a test knob of scripts/lib/changelog.py), else `docs/changelog` of the checkout.
    pub(crate) fn changelog_folder(&self) -> PathBuf {
        self.filled("HS_CHANGELOG_DIR").map_or_else(
            || self.repo_folder().join("docs").join("changelog"),
            PathBuf::from,
        )
    }
}
