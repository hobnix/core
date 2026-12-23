//! The machine as the core sees it: one adapter per system (ADR 0036 SA3).

use super::ShellTool;
#[cfg(any(test, feature = "fake"))]
use super::fake;
use super::{
    Accounts, CapacityProbe, Changelog, Config, DiskReads, DiskTree, Expiry, FirstRun, Git,
    HealthState, Incus, Journal, Kernel, Lookups, Machine, NetCards, NotifyChannels,
    NotifyProviders, NotifyRoute, PackageCatalog, PackageFolders, Packages, Parts, PoolLayout,
    ResticPrune, ResticRead, ResticRestorer, Scripts, Sensors, ShareAcls, Shells, StateDb,
    StatusReads, StorageProbe, Systemd, Ups, Zfs, socket,
};
use super::{
    accounts, capacity_probe, changelog, disk_reads, disk_tree, expiry, first_run, git,
    health_state, incus, iso, journal, kernel, lookups, machine,
};
use super::{
    net_cards, notify_channels, notify_providers, notify_route, package_catalog, package_folder,
    packages, parts, pool_layout, restic_prune, restic_read, restic_restore, scripts, sensors,
    share_acls, state_db, status_reads, storage_probe, systemd, ups, zfs,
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
    accounts: Box<dyn Accounts>,
    dc: Box<dyn super::Dc>,
    admin: Box<dyn super::Admin>,
    tokens: Box<dyn super::Tokens>,
    first_run: Box<dyn FirstRun>,
    net_cards: Box<dyn NetCards>,
    parts: Box<dyn Parts>,
    recipes: Box<dyn super::Recipes>,
    packages: Box<dyn Packages>,
    package_catalog: Box<dyn PackageCatalog>,
    package_folders: Box<dyn PackageFolders>,
    git: Box<dyn Git>,
    changelog: Box<dyn Changelog>,
    shells: Box<dyn Shells>,
    journal: Box<dyn Journal>,
    sensors: Box<dyn Sensors>,
    expiry: Box<dyn Expiry>,
    presets: Box<dyn super::Presets>,
    docker_state: Box<dyn super::DockerState>,
    iso: Box<dyn super::Iso>,
    ups: Box<dyn Ups>,
    notify_providers: Box<dyn NotifyProviders>,
    notify_channels: Box<dyn NotifyChannels>,
    health_state: Box<dyn HealthState>,
    pool_layout: Box<dyn PoolLayout>,
    storage_probe: Box<dyn StorageProbe>,
    capacity_probe: Box<dyn CapacityProbe>,
    zfs: Box<dyn Zfs>,
    restic: Box<dyn ResticRead>,
    restic_prune: Box<dyn ResticPrune>,
    restic_restore: Box<dyn ResticRestorer>,
    disk_tree: Box<dyn DiskTree>,
    disk_reads: Box<dyn DiskReads>,
    share_acls: Box<dyn ShareAcls>,
    state_db: Box<dyn StateDb>,
    status_reads: Box<dyn StatusReads>,
    notify_route: Box<dyn NotifyRoute>,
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
            accounts: Box::new(accounts::AccountsTool::new(config)),
            dc: Box::new(super::dc::DcTool::new(config)),
            admin: Box::new(super::admin::AdminFiles::new(config)),
            tokens: Box::new(super::tokens::TokenFile::new(config)),
            first_run: Box::new(first_run::FirstRunFile::new(config)),
            net_cards: Box::new(net_cards::NetCardFiles::new(config)),
            parts: Box::new(parts::PartFiles::new(config)),
            recipes: Box::new(super::recipes::RecipeFiles::new(config)),
            packages: Box::new(packages::PackageFiles::new(config)),
            package_catalog: Box::new(package_catalog::CatalogFiles::new(config)),
            package_folders: Box::new(package_folder::GitFolders::new(config)),
            git: Box::new(git::GitTool::new(config)),
            changelog: Box::new(changelog::ChangelogFiles::new(config)),
            shells: Box::new(ShellTool::new(config)),
            journal: Box::new(journal::JournalTool::new(config)),
            sensors: Box::new(sensors::SensorFiles::new(config)),
            expiry: Box::new(expiry::ExpiryFile::new(config)),
            presets: Box::new(super::presets::PresetFolder::new(config)),
            docker_state: Box::new(super::docker_state::DockerFiles::new(config)),
            iso: Box::new(iso::IsoFolder::new(config)),
            ups: Box::new(ups::UpsTool::new(config)),
            notify_providers: Box::new(notify_providers::ProviderScripts::new(config)),
            notify_channels: Box::new(notify_channels::ChannelFiles::new(config)),
            health_state: Box::new(health_state::HealthFiles::new(config)),
            pool_layout: Box::new(pool_layout::PoolLayoutFiles::new(config)),
            storage_probe: Box::new(storage_probe::StorageTools::new(config)),
            capacity_probe: Box::new(capacity_probe::CapacityTools::new(config)),
            zfs: Box::new(zfs::ZfsTool::new(config)),
            restic: Box::new(restic_read::ResticTool::new(config)),
            restic_prune: Box::new(restic_prune::ResticPruneTool::new(config)),
            restic_restore: Box::new(restic_restore::ResticRestorerTool::new(config)),
            disk_tree: Box::new(disk_tree::LsblkTool::new(config)),
            disk_reads: Box::new(disk_reads::DiskScripts::new(config)),
            share_acls: Box::new(share_acls::SambaTools::new(config)),
            state_db: Box::new(state_db::StateFile::new(config)),
            status_reads: Box::new(status_reads::StatusScripts::new(config)),
            notify_route: Box::new(notify_route::RouteFiles::new(config)),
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

    /// The app recipes and the files they leave in the state folder.
    pub fn recipes(&self) -> &dyn super::Recipes {
        self.recipes.as_ref()
    }

    /// The shell of the browser terminal.
    pub fn shells(&self) -> &dyn Shells {
        self.shells.as_ref()
    }

    /// The API tokens, as the plan of a change asks about them.
    pub fn tokens(&self) -> &dyn super::Tokens {
        self.tokens.as_ref()
    }

    /// The files and the clock the certificate of the domain controller needs.
    pub fn dc(&self) -> &dyn super::Dc {
        self.dc.as_ref()
    }

    /// What the plans of the admin chores read.
    pub fn admin(&self) -> &dyn super::Admin {
        self.admin.as_ref()
    }

    /// The users and groups of a server without a domain.
    pub fn accounts(&self) -> &dyn Accounts {
        self.accounts.as_ref()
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

    /// The preset files of the checkout.
    pub fn presets(&self) -> &dyn super::Presets {
        self.presets.as_ref()
    }

    /// The ISO library: its folder, the images and the instances that use them.
    pub fn iso(&self) -> &dyn super::Iso {
        self.iso.as_ref()
    }

    /// What the host keeps about Docker.
    pub fn docker_state(&self) -> &dyn super::DockerState {
        self.docker_state.as_ref()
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

    /// `restic`, read only.
    pub fn restic(&self) -> &dyn ResticRead {
        self.restic.as_ref()
    }

    /// `restic`, the calls of `hs backup prune`.
    pub fn restic_prune(&self) -> &dyn ResticPrune {
        self.restic_prune.as_ref()
    }

    /// `restic restore`, the call of `hs backup restore`.
    pub fn restic_restore(&self) -> &dyn ResticRestorer {
        self.restic_restore.as_ref()
    }

    /// `lsblk`, the tree of one disk.
    pub fn disk_tree(&self) -> &dyn DiskTree {
        self.disk_tree.as_ref()
    }

    /// The facts the routing of a push message reads: quiet hours, clock, held messages, host name.
    pub fn notify_route(&self) -> &dyn NotifyRoute {
        self.notify_route.as_ref()
    }

    /// The sources of the facts the Overview shows.
    pub fn status_reads(&self) -> &dyn StatusReads {
        self.status_reads.as_ref()
    }

    /// What the package repositories offer.
    pub fn package_catalog(&self) -> &dyn PackageCatalog {
        self.package_catalog.as_ref()
    }

    /// The files of the packages the signed indexes vouch for.
    #[must_use]
    pub fn package_folders(&self) -> &dyn PackageFolders {
        self.package_folders.as_ref()
    }

    /// The manifests of the packages and what was applied.
    pub fn packages(&self) -> &dyn Packages {
        self.packages.as_ref()
    }

    /// The state database of the disks.
    pub fn state_db(&self) -> &dyn StateDb {
        self.state_db.as_ref()
    }

    /// The Samba tools that say who may open a share.
    pub fn share_acls(&self) -> &dyn ShareAcls {
        self.share_acls.as_ref()
    }

    /// The scripts that read the disks for the health check.
    pub fn disk_reads(&self) -> &dyn DiskReads {
        self.disk_reads.as_ref()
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
            accounts: Box::new(fake::FakeAccounts::default()),
            dc: Box::new(fake::FakeDc::default()),
            admin: Box::new(fake::FakeAdmin::default()),
            tokens: Box::new(fake::FakeTokens::default()),
            first_run: Box::new(fake::FakeFirstRun::default()),
            net_cards: Box::new(fake::FakeNetCards::default()),
            parts: Box::new(fake::FakeParts::default()),
            recipes: Box::new(fake::FakeRecipes::default()),
            packages: Box::new(fake::FakePackages::default()),
            package_catalog: Box::new(fake::FakePackageCatalog::default()),
            package_folders: Box::new(fake::FakePackageFolders::default()),
            git: Box::new(fake::FakeGit::default()),
            changelog: Box::new(fake::FakeChangelog::default()),
            shells: Box::new(fake::FakeShells::default()),
            journal: Box::new(fake::FakeJournal::default()),
            sensors: Box::new(fake::FakeSensors::default()),
            expiry: Box::new(fake::FakeExpiry::default()),
            presets: Box::new(fake::FakePresets::default()),
            docker_state: Box::new(fake::FakeDockerState::default()),
            iso: Box::new(fake::FakeIso::default()),
            ups: Box::new(fake::FakeUps::default()),
            notify_providers: Box::new(fake::FakeNotifyProviders::default()),
            notify_channels: Box::new(fake::FakeNotifyChannels::default()),
            health_state: Box::new(fake::FakeHealthState::default()),
            pool_layout: Box::new(fake::FakePoolLayout::default()),
            storage_probe: Box::new(fake::FakeStorageProbe::default()),
            capacity_probe: Box::new(fake::FakeCapacityProbe::default()),
            zfs: Box::new(fake::FakeZfs::default()),
            restic: Box::new(fake::FakeResticRead::default()),
            restic_prune: Box::new(fake::FakeResticPrune::default()),
            restic_restore: Box::new(fake::FakeResticRestorer::default()),
            disk_tree: Box::new(fake::FakeDiskTree::default()),
            disk_reads: Box::new(fake::FakeDiskReads::default()),
            share_acls: Box::new(fake::FakeShareAcls::default()),
            state_db: Box::new(fake::FakeStateDb::default()),
            status_reads: Box::new(fake::FakeStatusReads::default()),
            notify_route: Box::new(fake::FakeNotifyRoute::default()),
            daemon_socket: None,
        }
    }
}

#[cfg(any(test, feature = "fake"))]
mod builders;
