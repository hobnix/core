//! The machine as the core sees it: one adapter per system (ADR 0036 SA3).

use super::ShellTool;
#[cfg(any(test, feature = "fake"))]
use super::fake;
use super::{
    CapacityProbe, Changelog, Config, Expiry, FirstRun, Git, HealthState, Incus, Journal, Kernel,
    Lookups, Machine, NetCards, NotifyChannels, NotifyProviders, Parts, PoolLayout, Scripts,
    Sensors, Shells, StorageProbe, Systemd, Ups, Zfs, socket,
};
use super::{
    capacity_probe, changelog, expiry, first_run, git, health_state, incus, journal, kernel,
    lookups, machine,
};
use super::{
    net_cards, notify_channels, notify_providers, parts, pool_layout, scripts, sensors,
    storage_probe, systemd, ups, zfs,
};
use std::path::PathBuf;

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
    health_state: Box<dyn HealthState>,
    pool_layout: Box<dyn PoolLayout>,
    storage_probe: Box<dyn StorageProbe>,
    capacity_probe: Box<dyn CapacityProbe>,
    zfs: Box<dyn Zfs>,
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
            health_state: Box::new(health_state::HealthFiles::new(config)),
            pool_layout: Box::new(pool_layout::PoolLayoutFiles::new(config)),
            storage_probe: Box::new(storage_probe::StorageTools::new(config)),
            capacity_probe: Box::new(capacity_probe::CapacityTools::new(config)),
            zfs: Box::new(zfs::ZfsTool::new(config)),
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

    /// The state files of the health check.
    pub fn health_state(&self) -> &dyn HealthState {
        self.health_state.as_ref()
    }

    /// Where the pools are, beside `machine.toml`.
    pub fn pool_layout(&self) -> &dyn PoolLayout {
        self.pool_layout.as_ref()
    }

    /// The questions about storage.
    pub fn storage_probe(&self) -> &dyn StorageProbe {
        self.storage_probe.as_ref()
    }

    /// The questions of the capacity check.
    pub fn capacity_probe(&self) -> &dyn CapacityProbe {
        self.capacity_probe.as_ref()
    }

    /// ZFS.
    pub fn zfs(&self) -> &dyn Zfs {
        self.zfs.as_ref()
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
            health_state: Box::new(fake::FakeHealthState::default()),
            pool_layout: Box::new(fake::FakePoolLayout::default()),
            storage_probe: Box::new(fake::FakeStorageProbe::default()),
            capacity_probe: Box::new(fake::FakeCapacityProbe::default()),
            zfs: Box::new(fake::FakeZfs::default()),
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

    /// The same bundle with this state of the health check.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_health_state(self, health_state: Box<dyn HealthState>) -> Host {
        Host {
            health_state,
            ..self
        }
    }

    /// The same bundle with this layout of the pools.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_pool_layout(self, pool_layout: Box<dyn PoolLayout>) -> Host {
        Host {
            pool_layout,
            ..self
        }
    }

    /// The same bundle with these questions about storage.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_storage_probe(self, storage_probe: Box<dyn StorageProbe>) -> Host {
        Host {
            storage_probe,
            ..self
        }
    }

    /// The same bundle with this ZFS.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_zfs(self, zfs: Box<dyn Zfs>) -> Host {
        Host { zfs, ..self }
    }

    /// The same bundle with these capacity questions.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_capacity_probe(self, capacity_probe: Box<dyn CapacityProbe>) -> Host {
        Host {
            capacity_probe,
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
