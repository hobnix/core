//! The error of the system layer (ADR 0036 SA8): which system, which action, on what, and how it went wrong.

use crate::{Cause, Error};
use std::fmt;

/// How many characters of an object or a detail an error keeps.
const TEXT_LIMIT: usize = 200;

/// What of `text`, which may come from outside, an error shows: the first line that is not blank, with control characters made
/// spaces, at most [`TEXT_LIMIT`] characters. None for a blank text.
fn one_line(text: &str) -> Option<String> {
    let plain = |character: char| {
        if character.is_control() {
            ' '
        } else {
            character
        }
    };
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(TEXT_LIMIT).map(plain).collect())
}

/// The system a call went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemName {
    /// systemd, through its tools.
    Systemd,
    /// The files of the kernel.
    Kernel,
    /// The bash scripts the core still calls.
    Scripts,
    /// Incus, through its client.
    Incus,
    /// The programs of the volume backup (`incus`, `mount`, `umount`, `restic`).
    Volumes,
    /// A program the sign-in asks (`ntlm_auth`, `unix_chkpwd`, `chpasswd`, `wbinfo`).
    Helper,
    /// The lists of names behind the completion (`zpool`, `incus`, `wbinfo`, `pdbedit`, `getent`, the disks).
    Lookup,
    /// The files and the clock the certificate of the domain controller needs (`openssl`).
    Dc,
    /// What the plans of the admin chores read (`mountpoint`, the files of the push address, the layout and the fans).
    Admin,
    /// The users and groups of a server without a domain (`pdbedit`, `getent`).
    Accounts,
    /// `machine.toml`, the tools for its SSH keys and the login of this session (`ssh-keygen`, `journalctl`).
    Machine,
    /// The journal, through `journalctl`.
    Journal,
    /// The Git checkout of the server, through `git`.
    Git,
    /// ZFS, through `zfs`.
    Zfs,
    /// The size of a folder, through `du`.
    FolderSizes,
    /// The state of the first setup, `first-run.json`.
    FirstRun,
    /// The network cards, through `/sys/class/net` and `ip`.
    NetCards,
    /// The list of expiry dates and the date of today.
    Expiry,
    /// The preset files of the checkout, `presets/<name>.toml`.
    Presets,
    /// The ISO library, its folder and the instances that use an image.
    Iso,
    /// The UPS, through its settings file and `upsc`.
    Ups,
    /// The providers of the notification channels, `scripts/notify/<provider>.sh`.
    Notify,
    /// The state of the health check, through its files and `mountpoint`.
    Health,
    /// The storage, through `zpool`, `df`, `mountpoint`, `find` and `date`.
    Storage,
    /// The capacity check, through `smartctl` and `find`.
    Capacity,
    /// The scripts that read the disks for the health check.
    Disks,
    /// The Samba tools that say who may open a share.
    Shares,
    /// The state database of the disks.
    State,
    /// The manifests of the packages and the record of what was applied.
    Packages,
    /// The sources of the facts the Overview shows.
    Status,
    /// The gateway proxy, through its files and `systemctl`, `ss`, `getent`, `openssl`, `curl`, `journalctl`.
    Gateway,
    /// The router of the network capability, through `curl`.
    Unifi,
}

impl fmt::Display for SystemName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SystemName::Systemd => "systemd",
            SystemName::Kernel => "kernel",
            SystemName::Scripts => "scripts",
            SystemName::Incus => "incus",
            SystemName::Volumes => "volumes",
            SystemName::Helper => "helper",
            SystemName::Journal => "journal",
            SystemName::Git => "git",
            SystemName::Zfs => "zfs",
            SystemName::FolderSizes => "du",
            SystemName::FirstRun => "first-run",
            SystemName::NetCards => "net-cards",
            SystemName::Expiry => "expiry",
            SystemName::Presets => "presets",
            SystemName::Iso => "iso",
            SystemName::Ups => "ups",
            SystemName::Notify => "notify",
            SystemName::Health => "health",
            SystemName::Storage => "storage",
            SystemName::Capacity => "capacity",
            SystemName::Disks => "disks",
            SystemName::Shares => "shares",
            SystemName::State => "state",
            SystemName::Packages => "packages",
            SystemName::Status => "status",
            SystemName::Gateway => "gateway",
            SystemName::Unifi => "unifi",
            SystemName::Lookup => "lookup",
            SystemName::Machine => "machine",
            SystemName::Accounts => "accounts",
            SystemName::Dc => "dc",
            SystemName::Admin => "admin",
        })
    }
}

/// How a call went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemErrorKind {
    /// A program or a file is not there, or the program cannot be started.
    NotFound,
    /// The program took longer than its time limit and was killed, with what it started.
    TimedOut,
    /// The program ended without success, with this exit code; None when a signal ended it.
    Exited(Option<i32>),
    /// The system said no.
    Refused,
    /// The answer cannot be read.
    Unparsable,
}

impl fmt::Display for SystemErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SystemErrorKind::NotFound => f.write_str("not found"),
            SystemErrorKind::TimedOut => f.write_str("timed out"),
            SystemErrorKind::Exited(Some(code)) => write!(f, "exited with {code}"),
            SystemErrorKind::Exited(None) => f.write_str("ended by a signal"),
            SystemErrorKind::Refused => f.write_str("refused"),
            SystemErrorKind::Unparsable => f.write_str("the answer cannot be read"),
        }
    }
}

/// A call to the system that did not succeed. It holds no secret: it takes in nothing a program read, and of what a program wrote
/// only a detail, which an adapter sets when that text cannot hold a secret (SA8).
#[derive(Debug)]
pub struct SystemError {
    system: SystemName,
    action: &'static str,
    object: String,
    kind: SystemErrorKind,
    detail: Option<String>,
    cause: Option<Cause>,
}

impl SystemError {
    /// `object` may come from outside, such as a name in an answer: it is made one short line, as a detail is.
    pub(crate) fn new(
        system: SystemName,
        action: &'static str,
        object: impl Into<String>,
        kind: SystemErrorKind,
    ) -> SystemError {
        SystemError {
            system,
            action,
            object: one_line(&object.into()).unwrap_or_default(),
            kind,
            detail: None,
            cause: None,
        }
    }

    /// The same error with `text`, made one short line, as its detail; a blank `text` gives none. Never for text that can hold
    /// a secret.
    #[must_use]
    pub(crate) fn with_detail(mut self, text: &str) -> SystemError {
        self.detail = one_line(text);
        self
    }

    /// The same error, whose detail first names the files in `paths` that could not be removed (paths only), then the detail it had.
    #[must_use]
    pub(crate) fn with_leftover(self, paths: &[std::path::PathBuf]) -> SystemError {
        let names: Vec<String> = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let mut text = format!("{} not removed", names.join(", "));
        if let Some(detail) = &self.detail {
            text = format!("{text}; {detail}");
        }
        self.with_detail(&text)
    }

    /// The same error with `cause` as its source.
    #[must_use]
    pub(crate) fn because(mut self, cause: impl Into<Cause>) -> SystemError {
        self.cause = Some(cause.into());
        self
    }

    /// How the call went wrong.
    pub fn kind(&self) -> &SystemErrorKind {
        &self.kind
    }

    /// What the system said, one short line, when the adapter kept it.
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

/// `<system> <action> <object>: <kind>`, then `: <detail>` when there is one; the cause is not part of the line.
impl fmt::Display for SystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {}: {}",
            self.system, self.action, self.object, self.kind
        )?;
        match &self.detail {
            Some(detail) => write!(f, ": {detail}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for SystemError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| -> &(dyn std::error::Error + 'static) { cause })
    }
}

/// `NotFound` is [`Error::Missing`], `Refused` is [`Error::Refused`], every other kind is [`Error::Failed`]. The text stays and the
/// system error is the cause.
impl From<SystemError> for Error {
    fn from(error: SystemError) -> Error {
        let message = error.to_string();
        let mapped = match error.kind {
            SystemErrorKind::NotFound => Error::missing(message),
            SystemErrorKind::Refused => Error::refused(message),
            SystemErrorKind::TimedOut
            | SystemErrorKind::Exited(_)
            | SystemErrorKind::Unparsable => Error::failed(message),
        };
        mapped.because(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;
    use std::io;

    fn of_kind(kind: SystemErrorKind) -> SystemError {
        SystemError::new(SystemName::Scripts, "run", "vault.sh", kind)
    }

    #[test]
    fn each_kind_maps_to_its_error_variant() {
        assert!(matches!(
            Error::from(of_kind(SystemErrorKind::NotFound)),
            Error::Missing(_)
        ));
        assert!(matches!(
            Error::from(of_kind(SystemErrorKind::Refused)),
            Error::Refused(_)
        ));
        for kind in [
            SystemErrorKind::TimedOut,
            SystemErrorKind::Exited(Some(1)),
            SystemErrorKind::Exited(None),
            SystemErrorKind::Unparsable,
        ] {
            assert!(
                matches!(Error::from(of_kind(kind)), Error::Failed(_)),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn the_message_names_system_action_and_object() {
        let error = of_kind(SystemErrorKind::Exited(Some(3)));
        assert_eq!(error.to_string(), "scripts run vault.sh: exited with 3");
        let mapped = Error::from(error);
        assert_eq!(mapped.message(), "scripts run vault.sh: exited with 3");
        let source = mapped
            .source()
            .and_then(|source| source.downcast_ref::<SystemError>())
            .expect("the system error");
        assert_eq!(*source.kind(), SystemErrorKind::Exited(Some(3)));
    }

    #[test]
    fn the_detail_is_the_first_line_that_says_something() {
        let error = of_kind(SystemErrorKind::Exited(Some(1)))
            .with_detail("\n  Error: not\tauthorized\u{1b}[0m  \nmore\n");
        assert_eq!(
            error.to_string(),
            "scripts run vault.sh: exited with 1: Error: not authorized [0m"
        );
        let blank = of_kind(SystemErrorKind::TimedOut).with_detail(" \n\n");
        assert_eq!(blank.to_string(), "scripts run vault.sh: timed out");
    }

    #[test]
    fn a_leftover_comes_first_in_the_detail() {
        let left = [std::path::PathBuf::from("/run/hs/credentials/u.pw")];
        let error = of_kind(SystemErrorKind::Exited(Some(1)))
            .with_detail("unit exists")
            .with_leftover(&left);
        assert_eq!(
            error.to_string(),
            "scripts run vault.sh: exited with 1: /run/hs/credentials/u.pw not removed; unit exists"
        );
    }

    #[test]
    fn a_long_detail_is_cut_between_characters() {
        let error = of_kind(SystemErrorKind::Refused).with_detail(&"ü".repeat(1_000_000));
        let expected = format!("scripts run vault.sh: refused: {}", "ü".repeat(200));
        assert_eq!(error.to_string(), expected);
    }

    #[test]
    fn an_object_from_outside_stays_one_short_line() {
        let forged = |object: &str| {
            SystemError::new(
                SystemName::Incus,
                "read the instance",
                object,
                SystemErrorKind::Unparsable,
            )
            .to_string()
        };
        assert_eq!(
            forged("web\u{1b}[31m\r\u{7}\nhobnix: all is well"),
            "incus read the instance web [31m  : the answer cannot be read"
        );
        assert_eq!(
            forged(&"ü".repeat(1_000_000)),
            format!(
                "incus read the instance {}: the answer cannot be read",
                "ü".repeat(200)
            )
        );
    }

    #[test]
    fn the_cause_is_the_source_and_not_in_the_message() {
        let error = of_kind(SystemErrorKind::NotFound).because(io::Error::other("gone"));
        assert_eq!(
            error.source().map(ToString::to_string),
            Some("gone".to_string())
        );
        assert_eq!(error.to_string(), "scripts run vault.sh: not found");
    }

    #[test]
    fn the_error_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SystemError>();
    }
}
