//! What each script gets from the environment of this program (ADR 0036 SA6). A script gets `PATH` and `LC_ALL=C` from the runner,
//! [`FIXED`], `HS_CALLER`, and those variables of its lists that are set. A script that starts to read another variable needs its
//! name here.
//!
//! The lists were made by reading the scripts, the files they source and the programs they run. No secret is in a list: the scripts
//! also know `HS_DISK_PASSPHRASE`, which none of these calls needs. `HS_GUIDED_TTY` is in none either: nobody can be asked here.

use super::super::config::Config;
use std::ffi::OsString;

/// What every script gets with a fixed value: plain English output.
pub(super) const FIXED: [(&str, &str); 2] = [("HS_PLAIN", "1"), ("HS_LANG", "en")];

/// Read by the programs the scripts run, and where the scripts are.
const TOOLS: &[&str] = &[
    "HS_SCRIPTS",
    // where incus and other tools keep what they know about their user
    "HOME",
    "TMPDIR",
    "TZ",
    "TZDIR",
    // who started a job (lib/job.sh), also read by tools
    "USER",
    "LOGNAME",
    "SUDO_USER",
    "INVOCATION_ID",
    // systemctl and systemd-run
    "DBUS_SYSTEM_BUS_ADDRESS",
    "SYSTEMD_BUS_TIMEOUT",
];

/// lib/ui.sh and what it sources: i18n.sh, setting.sh, refuse-code.sh.
const UI: &[&str] = &[
    "COLUMNS",
    "HS_ETC_DIR",
    "HS_JOBS_DIR",
    "HS_JOB_ID",
    "HS_JOB_PID",
    "HS_SETTINGS_DIR",
    "HS_STATE_DIR",
    "HS_STEP_N",
    "HS_STEP_TOTAL",
    "HS_T0",
];

/// lib/event.sh and lib/live.sh, and the programs behind them: state-db.py (also what it reads when it is loaded), live.sh with
/// `live_state.py`, `lib/pkg_events.py`.
const EVENTS_AND_LIVE: &[&str] = &[
    "HS_EVENT_DAYS",
    "HS_EVENT_EPHEMERAL_DAYS",
    "HS_EVENT_KEEP",
    "HS_EVENT_METRIC_DAYS",
    "HS_EVENT_NOROOT",
    "HS_EVENT_TOPICS",
    "HS_EVENT_VERBOSE",
    "HS_LIVE_LIMITS",
    "HS_LIVE_LOG",
    "HS_LIVE_SOCK",
    "HS_LIVE_TOPICS",
    "HS_LIVE_WAKE_LOG",
    "HS_NOW",
    "HS_PKG_EVENTS_DIR",
    "HS_PYTHON",
    "HS_RUN_DIR",
    "HS_SMART_FAIL_MEDIA",
    "HS_SMART_FAIL_REALLOC",
    "HS_SMART_HOLD_DAYS",
    "HS_SMART_STALE",
    "HS_SMART_WAKE_DAYS",
    "HS_SMART_WEAR_JUMP",
    "HS_STATE_DB",
    "HS_STATE_DIR",
    "HS_STATE_SMART_EVERY",
    "HS_STATE_STALE",
    "HS_STATE_WORSE_DAYS",
    "HS_USAGE_EVERY",
];

/// `hs_ext.py collector-list`, beside [`EVENTS_AND_LIVE`].
const EXTENSIONS: &[&str] = &[
    "HS_CAPABILITIES_FILE",
    "HS_CAPABILITIES_TSV",
    "HS_CAPABILITIES_TSV_OVERLAY",
    "HS_PACKAGES_DIR",
    "HS_WEB_PROXY_URL",
    "HS_WEB_VPS_HOST",
];

/// lib/job.sh as far as it runs here (the job itself gets its environment from `systemd-run`), and the job record writer:
/// job-record.py or `hobnix job-record`.
const JOB: &[&str] = &[
    "HOBNIX_BIN",
    "HOBNIX_LOG",
    "HS_ASK_DIR",
    "HS_ASK_TIMEOUT",
    // hs_poke_daemon: the socket of hobnixd
    "HS_DAEMON_SOCKET",
    // the paths of passphrase files, never a passphrase
    "HS_DISK_PASSPHRASE_FILE",
    "HS_UNRAID_PASSPHRASE_FILE",
    "HS_JOBS_DIR",
    "HS_JOB_ENV",
    "HS_JOB_ID",
    "HS_JOB_INITIATOR",
    "HS_JOB_KEY",
    "HS_JOB_KIND",
    "HS_JOB_NOBUMP",
    "HS_JOB_PARENT",
    "HS_JOB_RATE",
    "HS_JOB_RECORD",
    "HS_JOB_UNIT",
    "HS_RUN_DIR",
    "HS_SYSTEMCTL",
    "HS_UPTIME_FILE",
];

/// vault.sh with lib/vault.sh and lib/crypt.sh.
const VAULT: &[&str] = &[
    "HS_DISK_PASSPHRASE_FILE",
    "HS_RUN_DIR",
    "HS_SAMBA_PRIVATE",
    "HS_STATE_DIR",
    "HS_SYS_BLOCK",
    "HS_VAULT_DIR",
    "HS_VAULT_OPEN",
];

/// remote.sh with lib/secret.sh (and so lib/vault.sh, see [`VAULT`]), lib/instance.sh and lib/ilock.sh (which sources lib/bulklock.sh).
const REMOTE: &[&str] = &[
    "HOBNIX_BIN",
    "HOBNIX_LOG",
    "HS_BULK_HELD",
    "HS_BULK_PAUSE",
    "HS_CURL",
    "HS_DOMAIN_SHORT",
    "HS_HOST_KEY_FILE",
    "HS_HOST_NAME",
    "HS_ILOCK_DIR",
    "HS_ILOCK_HELD",
    "HS_INCUS",
    // the label of a lock names the job (lib/ilock.sh)
    "HS_JOB_ID",
    "HS_JOB_UNIT",
    "HS_LOCK",
    "HS_LOCK_ADMIN",
    "HS_MANAGE_USERS",
    "HS_MOUNTPOINT",
    "HS_MOUNT_CMD",
    "HS_NODE",
    "HS_OWNER",
    "HS_REMOTE_ROOT",
    "HS_SHARE_PERM",
    "HS_UMOUNT",
    "HS_WEB_PORT",
    // incus, which lib/instance.sh and the users of a domain run
    "INCUS_CONF",
    "INCUS_DIR",
    "INCUS_PROJECT",
    "INCUS_REMOTE",
    "INCUS_SOCKET",
    // the Samba tools
    "SMB_CONF_PATH",
];

/// manage-users.sh, which remote.sh runs, with lib/dc.sh, lib/users-backend.sh, lib/users-local.sh, lib/capability.sh, lib/admin.sh,
/// lib/machine.sh and machine-toml.py.
const USERS: &[&str] = &[
    "HS_ADMIN_USER_FILE",
    "HS_CAPABILITIES_FILE",
    "HS_CAPABILITIES_TSV",
    "HS_CAPABILITIES_TSV_OVERLAY",
    "HS_DC",
    "HS_GENERATED_DIR",
    "HS_MACHINE_CACHE",
    "HS_MACHINE_CACHE_TTL",
    "HS_MACHINE_EXAMPLE",
    "HS_MACHINE_FILE",
    "HS_NOLOGIN",
    "HS_USERS_BACKEND",
];

/// share-perm.sh, which remote.sh runs, with manage-shares.sh, lib/sharepath.sh, lib/bulkpath.sh, lib/pools.sh, share-cache.sh,
/// bulk-mount.sh and cache-mover.sh.
const SHARES: &[&str] = &[
    "HS_ADOPTING_DIR",
    "HS_ADOPT_CONTENT2",
    "HS_BULK",
    "HS_BULK_CLOSED",
    "HS_BULK_LOCKED",
    "HS_BULK_TYPE_FILE",
    "HS_CACHE_AGE",
    "HS_CACHE_MINFREE",
    "HS_DATA_ROOT",
    "HS_DETACHED_DIR",
    "HS_DETACHED_ROOT",
    "HS_DISKS_ROOT",
    "HS_FAST",
    "HS_FROM_SYNC",
    "HS_LOCK",
    "HS_MANAGE_SHARES",
    "HS_NET",
    "HS_PARITY_SKIP",
    "HS_POOLS_ROOT",
    "HS_RECOVER_DIR",
    "HS_ZFS",
];

/// `pkg.py stage-check`, lib/pkg-stage-check.sh and `lib/pkg_restart.py`, beside [`EXTENSIONS`].
const PACKAGES: &[&str] = &[
    "HS_BASH",
    "HS_BIN",
    "HS_BLUEPRINTS_FILE",
    "HS_CONFIG_DIR",
    "HS_INCUS",
    "HS_INCUS_TIMEOUT",
    "HS_INTEGRATIONS_STRICT",
    "HS_NIXOS_DIR",
    "HS_PACKAGES_ROOT",
    "HS_PKG_GIT_TIMEOUT",
    "HS_PKG_LOCK_WAIT",
    "HS_SETTINGS_DIR",
    "HS_STATE_DIR",
    "HS_TESTING",
    "HS_UNAME_M",
    "HS_VAULT_DIR",
];

/// manage-ct.sh with lib/instance.sh, lib/sharepath.sh (and lib/pools.sh), lib/ilock.sh (and lib/bulklock.sh, lib/incus-targets.sh).
const MANAGE_CT: &[&str] = &[
    "HS_BULK",
    "HS_BULK_HELD",
    "HS_BULK_PAUSE",
    "HS_BULK_TYPE_FILE",
    "HS_FAST",
    "HS_IGNORE_PAUSE",
    "HS_ILOCK_DIR",
    "HS_ILOCK_HELD",
    "HS_INCUS",
    "HS_JOB_ID",
    "HS_JOB_UNIT",
    "HS_LOCK",
    "HS_LOCK_ADMIN",
    "HS_MOUNTPOINT",
    "HS_NET",
    "HS_OWNER",
    "HS_POOLS_ROOT",
    "HS_PYTHON",
    "HS_ZFS",
    // incus, which manage-ct.sh runs
    "INCUS_CONF",
    "INCUS_DIR",
    "INCUS_PROJECT",
    "INCUS_REMOTE",
    "INCUS_SOCKET",
];

/// notify.sh with what it sources: the channels (lib/channels.sh and the providers in notify/), the routes (lib/notify-route.sh) and
/// lib/ntfy.sh. The channel addresses (`HS_NOTIFY_URL`, `HS_NOTIFY_URL_SECOND`, `HS_HEARTBEAT_URL`) are in no list: they can hold a
/// secret, so notify.sh reads them from the settings and the root-only channel files.
const NOTIFY: &[&str] = &[
    "HS_HELD_DIR",
    "HS_HELD_MAX",
    "HS_NOTIFY_CHANNELS_DIR",
    "HS_NOTIFY_KEYS",
    "HS_NOTIFY_NO_SUDO",
    "HS_NOTIFY_PROVIDERS",
    "HS_NOTIFY_SECOND_MIN",
    "HS_NOTIFY_STRICT",
    "HS_NOTIFY_TIMEOUT",
    "HS_NOW_HM",
    "HS_QUIET_HOURS",
    "NTFY_HOST",
    "NTFY_TIMEOUT",
];

/// `event-notify.sh --spools`: where the media helpers leave their events (lib/sharepath.sh reads the lists of [`SHARES`]).
const EVENT_SPOOL: &[&str] = &["HS_EVENT_SPOOL", "HS_MEDIA_SHARE"];

/// overview-status.sh (`hs sys status`): its knobs (named in its header), lib/pools.sh and lib/version.sh. The scripts it runs side by
/// side (unlock.sh, jobs.sh, share-cache.sh, disk-health.sh) read the lists above.
const OVERVIEW: &[&str] = &[
    "HS_DISK_HEALTH",
    "HS_JOBS",
    "HS_LOCKED_MARKER",
    "HS_MONITOR",
    "HS_REPO",
    "HS_SHARE_CACHE",
    "HS_SNAPRAID_CONF",
    "HS_UNLOCK",
];

/// `vault.sh usage`.
/// storage-incident.sh `--alert-line` (what `collect` reads): the knobs of the script and of lib/pools.sh and lib/machine.sh. The words
/// of the programs it runs have lists of their own where they are run by this program.
const STORAGE_INCIDENT: &[&str] = &[
    "HS_BULK_TYPE_FILE",
    "HS_CT_POOLS",
    "HS_DISK_DETACH",
    "HS_DISK_HEALTH",
    "HS_GENERATED_DIR",
    "HS_INCIDENT_FULL",
    "HS_INCIDENT_PAUSED",
    "HS_INCIDENT_SKIPPED",
    "HS_INCIDENT_UNLISTED",
    "HS_INCUS",
    "HS_INCUS_STATE_WAIT",
    "HS_JOBS",
    "HS_LOCK_ADMIN",
    "HS_MACHINE_EXAMPLE",
    "HS_MACHINE_FILE",
    "HS_MANAGE_POOL",
    "HS_MONITOR",
    "HS_MOUNTPOINT",
    "HS_NOROOT",
    "HS_POOLS_ROOT",
    "HS_PYTHON",
    "HS_SHARE_OVERVIEW",
    "HS_ZPOOL",
];

/// storage-incident.sh `--alert-line`, run by the health check for the line of its push message.
pub(super) const STORAGE_INCIDENT_ALERT: &[&[&str]] = &[TOOLS, UI, STORAGE_INCIDENT];

pub(super) const VAULT_USAGE: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, VAULT];
/// lib/job-start.sh.
pub(super) const START_JOB: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, JOB];
/// remote.sh and the scripts it runs.
pub(super) const REMOTE_SCRIPT: &[&[&str]] =
    &[TOOLS, UI, EVENTS_AND_LIVE, VAULT, REMOTE, USERS, SHARES];
/// lib/event-emit.sh.
pub(super) const EMIT_EVENT: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE];
/// live.sh.
pub(super) const REFRESH_LIVE: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE];
/// lib/job-bump.sh: lib/job.sh and state-db.py.
pub(super) const BUMP_JOB_RECORDS: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, JOB];
/// `manage-ct.sh <name> --users`.
pub(super) const MANAGE_CT_USERS: &[&[&str]] = &[TOOLS, UI, MANAGE_CT];
/// notify.sh (it sources lib/event.sh).
pub(super) const NOTIFY_SCRIPT: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, NOTIFY];
/// `docker-registry-change.sh --internal ...`: what it sources reads the lists of [`VAULT`] (lib/secret.sh, lib/vault.sh) and the state folder.
pub(super) const REGISTRY_SCRIPT: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, VAULT];
/// `event-notify.sh --spools`.
pub(super) const EVENT_SPOOLS: &[&[&str]] = &[TOOLS, UI, SHARES, EVENT_SPOOL];
/// A program of a package operation (`lib/ext_proto.py`), which gets what a command of a package finds.
pub(super) const PACKAGE_PROGRAM: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE];
/// The checks of a staged package and the services of an installed one.
pub(super) const PACKAGE_STAGE: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, EXTENSIONS, PACKAGES];
/// `hs_ext.py collector-list`, the extension packages for the live collector.
pub(super) const EXTENSION_LIST: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, EXTENSIONS];
/// overview-status.sh, the facts of the Overview and the sign-in page.
pub(super) const OVERVIEW_STATUS: &[&[&str]] = &[TOOLS, UI, EVENTS_AND_LIVE, OVERVIEW];

/// What `HS_CALLER` of a script is.
#[derive(Debug, Clone, Copy)]
pub(super) enum Caller {
    /// The caller of this program, `ui` when none is named: a job records who asked for it.
    OrUi,
    /// The caller of this program, none when none is named.
    AsGiven,
}

/// The variables of one script, taken from the configuration.
#[derive(Debug)]
pub(super) struct Environment {
    pub(super) variables: Vec<(&'static str, OsString)>,
}

impl Environment {
    pub(super) fn of(config: &Config, lists: &[&[&'static str]], caller: Caller) -> Environment {
        let mut names: Vec<&'static str> = lists.iter().copied().flatten().copied().collect();
        names.sort_unstable();
        names.dedup();
        let mut variables: Vec<(&'static str, OsString)> = config
            .named(names)
            .map(|(name, value)| (name, value.to_os_string()))
            .collect();
        variables.extend(FIXED.map(|(name, value)| (name, OsString::from(value))));
        let given = config.filled("HS_CALLER");
        let caller = match caller {
            Caller::OrUi => Some(given.unwrap_or("ui")),
            Caller::AsGiven => given,
        };
        variables.extend(caller.map(|caller| ("HS_CALLER", OsString::from(caller))));
        Environment { variables }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&[&[&str]]; 12] = [
        VAULT_USAGE,
        START_JOB,
        REMOTE_SCRIPT,
        EMIT_EVENT,
        REFRESH_LIVE,
        BUMP_JOB_RECORDS,
        NOTIFY_SCRIPT,
        REGISTRY_SCRIPT,
        EVENT_SPOOLS,
        OVERVIEW_STATUS,
        STORAGE_INCIDENT_ALERT,
        EXTENSION_LIST,
    ];

    fn config(names: &[&'static str]) -> Config {
        Config::from_variables(names.iter().map(|name| (*name, "set")))
    }

    fn names_of(environment: &Environment) -> Vec<&'static str> {
        environment
            .variables
            .iter()
            .map(|(name, _)| *name)
            .collect()
    }

    #[test]
    fn every_script_learns_who_runs_it() {
        for lists in ALL {
            let handed =
                Environment::of(&config(&["SUDO_USER", "USER", "HOME"]), lists, Caller::OrUi);
            let names = names_of(&handed);
            for expected in [
                "SUDO_USER",
                "USER",
                "HOME",
                "HS_PLAIN",
                "HS_LANG",
                "HS_CALLER",
            ] {
                assert!(names.contains(&expected), "{expected}");
            }
        }
    }

    #[test]
    fn no_list_hands_on_a_secret_a_terminal_or_what_the_runner_sets() {
        let kept_back = [
            "HS_DISK_PASSPHRASE",
            "PASSWD",
            "HS_NOTIFY_URL",
            "HS_NOTIFY_URL_SECOND",
            "HS_HEARTBEAT_URL",
            "HS_GUIDED_TTY",
            "PATH",
            "LC_ALL",
            "HS_PLAIN",
            "HS_LANG",
            "HS_CALLER",
        ];
        for lists in ALL {
            for name in lists.iter().copied().flatten() {
                assert!(!kept_back.contains(name), "{name}");
            }
        }
    }

    #[test]
    fn only_set_variables_of_the_lists_go_on_and_each_once() {
        let handed = Environment::of(
            &config(&["HS_STATE_DIR", "HS_NOT_LISTED", "HS_PLAIN"]),
            REMOTE_SCRIPT,
            Caller::AsGiven,
        );
        let mut names = names_of(&handed);
        names.sort_unstable();
        assert_eq!(names, ["HS_LANG", "HS_PLAIN", "HS_STATE_DIR"]);
        assert!(
            handed
                .variables
                .contains(&("HS_PLAIN", OsString::from("1")))
        );
    }

    #[test]
    fn the_caller_is_ui_only_where_a_default_is_wanted() {
        let given = |caller: &str, rule| {
            let config = Config::from_variables([("HS_CALLER", caller)]);
            Environment::of(&config, EMIT_EVENT, rule)
                .variables
                .into_iter()
                .find(|(name, _)| *name == "HS_CALLER")
                .map(|(_, value)| value)
        };
        assert_eq!(given("", Caller::OrUi), Some(OsString::from("ui")));
        assert_eq!(given("timer", Caller::OrUi), Some(OsString::from("timer")));
        assert_eq!(given("", Caller::AsGiven), None);
        assert_eq!(given("web", Caller::AsGiven), Some(OsString::from("web")));
    }
}
