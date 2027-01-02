//! The machine as the core sees it: one adapter per system (ADR 0036 SA3).

use super::ShellTool;
#[cfg(any(test, feature = "fake"))]
use super::fake;
use super::{
    Accounts, CapacityProbe, Changelog, Config, DiskReads, DiskTree, Expiry, FirstRun, FolderSizes,
    Git, HealthState, Incus, Journal, Kernel, Lookups, Machine, NetCards, NotifyChannels,
    NotifyProviders, NotifyRoute, PackageCatalog, PackageFolders, PackageStore, Packages, Parts,
    PoolLayout, ResticPrune, ResticRead, ResticRestorer, Scripts, Sensors, ShareAcls, Shells,
    StateDb, StatusReads, StorageProbe, Systemd, Ups, Zfs, socket,
};
use super::{
    accounts, capacity_probe, changelog, disk_reads, disk_tree, expiry, first_run, folder_sizes,
    git, health_state, incus, iso, journal, kernel, lookups, machine,
};
use super::{
    bundle_tools, net_cards, notify_channels, notify_providers, notify_route, package_catalog,
    package_folder, package_store, package_tools, packages, parts, pool_layout, restic_prune,
    restic_read, restic_restore, scripts, sensors, share_acls, state_db, status_reads,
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
    accounts: Box<dyn Accounts>,
    dc: Box<dyn super::Dc>,
    admin: Box<dyn super::Admin>,
    tokens: Box<dyn super::Tokens>,
    first_run: Box<dyn FirstRun>,
    net_cards: Box<dyn NetCards>,
    net_reads: Box<dyn super::NetReads>,
    unifi: Box<dyn super::Unifi>,
    gateway: Box<dyn super::Gateway>,
    proxy: Box<dyn super::Proxy>,
    service_files: Box<dyn super::ServiceFiles>,
    parts: Box<dyn Parts>,
    recipes: Box<dyn super::Recipes>,
    probe: Box<dyn super::Probe>,
    storage_pools: Box<dyn super::StoragePools>,
    incus_reads: Box<dyn super::IncusReads>,
    packages: Box<dyn Packages>,
    package_catalog: Box<dyn PackageCatalog>,
    package_folders: Box<dyn PackageFolders>,
    package_store: Box<dyn PackageStore>,
    package_tools: Box<dyn super::PackageTools>,
    bundle_tools: Box<dyn super::BundleTools>,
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
    folder_sizes: Box<dyn FolderSizes>,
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
            net_reads: Box::new(super::net_reads::NetReadTools::new(config)),
            unifi: Box::new(super::unifi::UnifiRouter::new(config)),
            gateway: Box::new(super::gateway::GatewayTools::new(config)),
            proxy: Box::new(super::proxy::ProxyScripts::new(config)),
            service_files: Box::new(super::service_files::ServiceFolder::new(config)),
            parts: Box::new(parts::PartFiles::new(config)),
            recipes: Box::new(super::recipes::RecipeFiles::new(config)),
            probe: Box::new(super::probe::SocketProbe),
            storage_pools: Box::new(super::storage_pools::StoragePoolTool::new(config)),
            incus_reads: Box::new(super::incus_reads::IncusReadTool::new(config)),
            packages: Box::new(packages::PackageFiles::new(config)),
            package_catalog: Box::new(package_catalog::CatalogFiles::new(config)),
            package_folders: Box::new(package_folder::GitFolders::new(config)),
            package_store: Box::new(package_store::PackageStoreFiles::new(config)),
            package_tools: Box::new(package_tools::ScriptTools::new(config)),
            bundle_tools: Box::new(bundle_tools::ScriptBundleTools::new(config)),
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
            folder_sizes: Box::new(folder_sizes::DuTool::new(config)),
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
            net_reads: Box::new(fake::FakeNetReads::default()),
            unifi: Box::new(fake::FakeUnifi::default()),
            gateway: Box::new(fake::FakeGateway::default()),
            proxy: Box::new(fake::FakeProxy::default()),
            service_files: Box::new(fake::FakeServiceFiles::default()),
            parts: Box::new(fake::FakeParts::default()),
            recipes: Box::new(fake::FakeRecipes::default()),
            probe: Box::new(fake::FakeProbe::default()),
            storage_pools: Box::new(fake::FakeStoragePools::default()),
            incus_reads: Box::new(fake::FakeIncusReads::default()),
            packages: Box::new(fake::FakePackages::default()),
            package_catalog: Box::new(fake::FakePackageCatalog::default()),
            package_folders: Box::new(fake::FakePackageFolders::default()),
            package_store: Box::new(fake::FakePackageStore::default()),
            package_tools: Box::new(fake::FakePackageTools::default()),
            bundle_tools: Box::new(fake::FakeBundleTools::default()),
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
            folder_sizes: Box::new(fake::FakeFolderSizes::default()),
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

mod accessors;
#[cfg(any(test, feature = "fake"))]
mod builders;
