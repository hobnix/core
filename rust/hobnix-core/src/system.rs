//! The only code of the core that starts a program, reads a kernel file or reaches a socket of another service (ADR 0036 SA1).
//!
//! There is one trait per system, with a real adapter and, for tests, a fake. [`Host`] holds one of each and is built once from
//! [`Config`], the only place that reads the environment (SA3). The adapters use the system's own tools (SA9):
//!
//! - [`Systemd`]: `systemctl is-active`, which answers with one word of text; `systemd-run` and `systemctl stop`, which answer
//!   with their exit code; `busctl monitor --json=short`, followed line by line, for the state changes of the units.
//! - [`Kernel`]: the files under `/proc` and `/dev`.
//! - [`VolumeTools`]: `incus query`, `mount`, `umount`, `restic backup` and the mount table of the volume backup.
//! - [`Changelog`]: the entry files of `docs/changelog` and the guides they point to.
//! - [`Git`]: `git`, read only, as the owner of the checkout.
//! - [`Parts`]: the folders of the optional parts and the file of the capabilities the system was built with.
//! - [`FirstRun`]: `first-run.json`, the state of the first setup and the wizard after it.
//! - [`NetCards`]: `/sys/class/net` and `ip`, which say which network cards there are and which address `br0` has.
//! - [`Machine`]: `machine.toml`, `ssh-keygen` and `journalctl` for the SSH keys and the login of this session.
//! - [`Scripts`]: the bash scripts the core still calls, which answer with lines of text.
//! - [`Incus`]: the `incus` client, which answers with JSON.
//! - [`Journal`]: `journalctl`, which answers with the lines of the journal.
//! - [`run_with_stdin`]: the programs the sign-in asks, which read a password on their input and answer with a line or an exit code.
//! - [`socket`]: the datagrams to the web server, to `hobnixd` and to systemd's notify socket, and the poke socket of `hobnixd`.
//!
//! Every program is started by one runner (SA6, module `process`); a program that is followed line by line has a handle of its own
//! ([`LineFollower`], SA7).

mod changelog;
mod config;
mod error;
mod expiry;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod first_run;
mod flock;
mod follow;
mod git;
mod handoff;
mod helper;
mod incus;
mod journal;
mod kernel;
mod lookups;
mod machine;
mod net_cards;
mod notify_channels;
mod notify_providers;
mod parts;
mod process;
mod program;
mod scripts;
mod sensors;
mod shells;
mod shlex;
pub mod socket;
mod systemd;
mod ups;
mod volumes;

pub use changelog::Changelog;
pub use config::Config;
pub use error::{SystemError, SystemErrorKind, SystemName};
pub use expiry::Expiry;
pub use first_run::{FirstRun, Wizard};
pub use flock::FlockMode;
pub use follow::{Followed, LINE_LIMIT, LineFollower};
pub use git::{Git, Revision};
pub use handoff::hand_off;
pub use helper::{HELPER_OUTPUT_LIMIT, HelperOutput, run_with_stdin};
pub use incus::{Incus, Instance, InstanceType};
pub use journal::Journal;
pub(crate) use kernel::os_random;
pub use kernel::{Kernel, host_name};
pub use lookups::Lookups;
pub use machine::Machine;
pub(crate) use machine::edit::{EditError, emit, float_of};
pub use net_cards::NetCards;
pub use notify_channels::{Channel, ChannelSource, NotifyChannels, ProviderAnswer};
pub use notify_providers::{NotifyProviders, ProviderInfo};
pub use parts::{Overlay, PartFolder, Parts, Switch};
pub use scripts::{JobSpec, LiveRead, Push, Scripts, SysChange};
pub use sensors::{Chip, Reading, ReadingKind, Sensors};
pub use shells::{Shell, ShellSignal, ShellTool, Shells};
use std::path::PathBuf;
pub(crate) use systemd::is_credential_name;
pub use systemd::{
    ActiveState, JobUnit, StartReport, Systemd, UnitCredential, UnitName, UnitState,
};
pub use ups::Ups;
pub use volumes::{ResticBackup, ResticRepository, ResticRestore, VolumeTools};

/// The machine as the core sees it: one adapter per system.
#[derive(Debug)]
pub struct Host {
    systemd: Box<dyn Systemd>,
    kernel: Box<dyn Kernel>,
    scripts: Box<dyn Scripts>,
    incus: Box<dyn Incus>,
    lookups: Box<dyn Lookups>,
    machine: Box<dyn Machine>,
    first_run: Box<dyn FirstRun>,
    net_cards: Box<dyn NetCards>,
    parts: Box<dyn Parts>,
    git: Box<dyn Git>,
    changelog: Box<dyn Changelog>,
    shells: Box<dyn Shells>,
    journal: Box<dyn Journal>,
    sensors: Box<dyn Sensors>,
    expiry: Box<dyn Expiry>,
    ups: Box<dyn Ups>,
    notify_providers: Box<dyn NotifyProviders>,
    notify_channels: Box<dyn NotifyChannels>,
    daemon_socket: Option<PathBuf>,
}

impl Host {
    /// This machine, set up as `config` says. Programs are looked up here, once.
    pub fn from_config(config: &Config) -> Host {
        Host {
            systemd: Box::new(systemd::SystemctlTool::new(config)),
            kernel: Box::new(kernel::ProcKernel::new(config)),
            scripts: Box::new(scripts::BashScripts::new(config)),
            incus: Box::new(incus::IncusTool::new(config)),
            lookups: Box::new(lookups::LookupTool::new(config)),
            machine: Box::new(machine::MachineTool::new(config)),
            first_run: Box::new(first_run::FirstRunFile::new(config)),
            net_cards: Box::new(net_cards::NetCardFiles::new(config)),
            parts: Box::new(parts::PartFiles::new(config)),
            git: Box::new(git::GitTool::new(config)),
            changelog: Box::new(changelog::ChangelogFiles::new(config)),
            shells: Box::new(ShellTool::new(config)),
            journal: Box::new(journal::JournalTool::new(config)),
            sensors: Box::new(sensors::SensorFiles::new(config)),
            expiry: Box::new(expiry::ExpiryFile::new(config)),
            ups: Box::new(ups::UpsTool::new(config)),
            notify_providers: Box::new(notify_providers::ProviderScripts::new(config)),
            notify_channels: Box::new(notify_channels::ChannelFiles::new(config)),
            daemon_socket: Some(config.daemon_socket()),
        }
    }

    /// Pokes `hobnixd` with `word` (ADR 0041), best effort: a lost poke is found by the daemon's periodic look. A host of fakes
    /// pokes nobody unless [`Host::with_daemon_socket`] named a socket. Gives whether the datagram was handed over.
    pub fn poke_daemon(&self, word: socket::PokeWord) -> bool {
        self.daemon_socket
            .as_deref()
            .is_some_and(|path| socket::poke_daemon(path, word))
    }

    /// The service manager.
    pub fn systemd(&self) -> &dyn Systemd {
        self.systemd.as_ref()
    }

    /// The kernel.
    pub fn kernel(&self) -> &dyn Kernel {
        self.kernel.as_ref()
    }

    /// The bash scripts.
    pub fn scripts(&self) -> &dyn Scripts {
        self.scripts.as_ref()
    }

    /// Incus.
    pub fn incus(&self) -> &dyn Incus {
        self.incus.as_ref()
    }

    /// The lists of names behind the completion.
    pub fn lookups(&self) -> &dyn Lookups {
        self.lookups.as_ref()
    }

    /// The changelog of the checkout.
    pub fn changelog(&self) -> &dyn Changelog {
        self.changelog.as_ref()
    }

    /// The Git checkout of the server, read only.
    pub fn git(&self) -> &dyn Git {
        self.git.as_ref()
    }

    /// The folders of the optional parts and the capabilities the system was built with.
    pub fn parts(&self) -> &dyn Parts {
        self.parts.as_ref()
    }

    /// The shell of the browser terminal.
    pub fn shells(&self) -> &dyn Shells {
        self.shells.as_ref()
    }

    /// The settings file of the machine and the login of this session.
    pub fn machine(&self) -> &dyn Machine {
        self.machine.as_ref()
    }

    /// The network cards.
    pub fn net_cards(&self) -> &dyn NetCards {
        self.net_cards.as_ref()
    }

    /// The state of the first setup.
    pub fn first_run(&self) -> &dyn FirstRun {
        self.first_run.as_ref()
    }

    /// The journal.
    pub fn journal(&self) -> &dyn Journal {
        self.journal.as_ref()
    }

    /// The processor and the sensors of the board.
    pub fn sensors(&self) -> &dyn Sensors {
        self.sensors.as_ref()
    }

    /// The list of things that run out on a date, and today's date.
    pub fn expiry(&self) -> &dyn Expiry {
        self.expiry.as_ref()
    }

    /// The UPS (battery backup).
    pub fn ups(&self) -> &dyn Ups {
        self.ups.as_ref()
    }

    /// The providers of the notification channels.
    pub fn notify_providers(&self) -> &dyn NotifyProviders {
        self.notify_providers.as_ref()
    }

    /// The notification channels.
    pub fn notify_channels(&self) -> &dyn NotifyChannels {
        self.notify_channels.as_ref()
    }

    /// A bundle of other adapters, such as those of [`fake`]. Its Incus has no instance; [`Host::with_incus`] gives another.
    #[cfg(any(test, feature = "fake"))]
    pub fn with(
        systemd: Box<dyn Systemd>,
        kernel: Box<dyn Kernel>,
        scripts: Box<dyn Scripts>,
    ) -> Host {
        Host {
            systemd,
            kernel,
            scripts,
            incus: Box::new(fake::FakeIncus::default()),
            lookups: Box::new(fake::FakeLookups::default()),
            machine: Box::new(fake::FakeMachine::default()),
            first_run: Box::new(fake::FakeFirstRun::default()),
            net_cards: Box::new(fake::FakeNetCards::default()),
            parts: Box::new(fake::FakeParts::default()),
            git: Box::new(fake::FakeGit::default()),
            changelog: Box::new(fake::FakeChangelog::default()),
            shells: Box::new(fake::FakeShells::default()),
            journal: Box::new(fake::FakeJournal::default()),
            sensors: Box::new(fake::FakeSensors::default()),
            expiry: Box::new(fake::FakeExpiry::default()),
            ups: Box::new(fake::FakeUps::default()),
            notify_providers: Box::new(fake::FakeNotifyProviders::default()),
            notify_channels: Box::new(fake::FakeNotifyChannels::default()),
            daemon_socket: None,
        }
    }

    /// The same bundle with this Incus.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_incus(self, incus: Box<dyn Incus>) -> Host {
        Host { incus, ..self }
    }

    /// The same bundle with these lists of names.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_lookups(self, lookups: Box<dyn Lookups>) -> Host {
        Host { lookups, ..self }
    }

    /// The same bundle with this changelog.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_changelog(self, changelog: Box<dyn Changelog>) -> Host {
        Host { changelog, ..self }
    }

    /// The same bundle with this Git checkout.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_git(self, git: Box<dyn Git>) -> Host {
        Host { git, ..self }
    }

    /// The same bundle with these parts.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_parts(self, parts: Box<dyn Parts>) -> Host {
        Host { parts, ..self }
    }

    /// The same bundle with these shells.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_shells(self, shells: Box<dyn Shells>) -> Host {
        Host { shells, ..self }
    }

    /// The same bundle with this machine.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_machine(self, machine: Box<dyn Machine>) -> Host {
        Host { machine, ..self }
    }

    /// The same bundle with these network cards.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_net_cards(self, net_cards: Box<dyn NetCards>) -> Host {
        Host { net_cards, ..self }
    }

    /// The same bundle with this state of the first setup.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_first_run(self, first_run: Box<dyn FirstRun>) -> Host {
        Host { first_run, ..self }
    }

    /// The same bundle with this journal.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_journal(self, journal: Box<dyn Journal>) -> Host {
        Host { journal, ..self }
    }

    /// The same bundle with this processor and these sensors.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_sensors(self, sensors: Box<dyn Sensors>) -> Host {
        Host { sensors, ..self }
    }

    /// The same bundle with this list of expiry dates.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_expiry(self, expiry: Box<dyn Expiry>) -> Host {
        Host { expiry, ..self }
    }

    /// The same bundle with this UPS.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_ups(self, ups: Box<dyn Ups>) -> Host {
        Host { ups, ..self }
    }

    /// The same bundle with these notification providers.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_notify_providers(self, notify_providers: Box<dyn NotifyProviders>) -> Host {
        Host {
            notify_providers,
            ..self
        }
    }

    /// The same bundle with these notification channels.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_notify_channels(self, notify_channels: Box<dyn NotifyChannels>) -> Host {
        Host {
            notify_channels,
            ..self
        }
    }

    /// The same bundle, poking `hobnixd` at this socket.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_daemon_socket(self, path: PathBuf) -> Host {
        Host {
            daemon_socket: Some(path),
            ..self
        }
    }
}
