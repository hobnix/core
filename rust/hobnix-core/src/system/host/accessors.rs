//! The read access to the adapters of [`Host`], one method for each (ADR 0036 SA1).

use super::Host;
use crate::system::{
    Accounts, Admin, CapacityProbe, Changelog, Dc, DiskReads, DiskTree, DockerState, Expiry,
    FirstRun, FolderSizes, Git, HealthState, Incus, IncusReads, Iso, Journal, Kernel, Lookups,
    Machine, NetCards, NotifyChannels, NotifyProviders, NotifyRoute, PackageCatalog,
    PackageFolders, PackageStore, Packages, Parts, PoolLayout, Presets, Probe, Recipes,
    ResticPrune, ResticRead, ResticRestorer, Scripts, Sensors, ShareAcls, Shells, StateDb,
    StatusReads, StoragePools, StorageProbe, Systemd, Tokens, Ups, Zfs,
};

impl Host {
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
    pub fn recipes(&self) -> &dyn Recipes {
        self.recipes.as_ref()
    }

    /// The profiles of Incus and the snapshots of an instance.
    pub fn incus_reads(&self) -> &dyn IncusReads {
        self.incus_reads.as_ref()
    }

    /// The look at an app: a port, a page.
    pub fn probe(&self) -> &dyn Probe {
        self.probe.as_ref()
    }

    /// The storage pools of Incus with their space.
    pub fn storage_pools(&self) -> &dyn StoragePools {
        self.storage_pools.as_ref()
    }

    /// The shell of the browser terminal.
    pub fn shells(&self) -> &dyn Shells {
        self.shells.as_ref()
    }

    /// The API tokens, as the plan of a change asks about them.
    pub fn tokens(&self) -> &dyn Tokens {
        self.tokens.as_ref()
    }

    /// The files and the clock the certificate of the domain controller needs.
    pub fn dc(&self) -> &dyn Dc {
        self.dc.as_ref()
    }

    /// What the plans of the admin chores read.
    pub fn admin(&self) -> &dyn Admin {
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

    /// What the reads of the network ask.
    pub fn net_reads(&self) -> &dyn super::super::NetReads {
        self.net_reads.as_ref()
    }

    /// The router of the network capability.
    pub fn unifi(&self) -> &dyn super::super::Unifi {
        self.unifi.as_ref()
    }

    /// The gateway proxy.
    pub fn gateway(&self) -> &dyn super::super::Gateway {
        self.gateway.as_ref()
    }

    /// The reverse proxy and what the services answer.
    pub fn proxy(&self) -> &dyn super::super::Proxy {
        self.proxy.as_ref()
    }

    /// The descriptions of the services.
    pub fn service_files(&self) -> &dyn super::super::ServiceFiles {
        self.service_files.as_ref()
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
    pub fn presets(&self) -> &dyn Presets {
        self.presets.as_ref()
    }

    /// The ISO library: its folder, the images and the instances that use them.
    pub fn iso(&self) -> &dyn Iso {
        self.iso.as_ref()
    }

    /// What the host keeps about Docker.
    pub fn docker_state(&self) -> &dyn DockerState {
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

    /// The sizes of folders.
    pub fn folder_sizes(&self) -> &dyn FolderSizes {
        self.folder_sizes.as_ref()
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

    /// The writes of a package install.
    pub fn package_store(&self) -> &dyn PackageStore {
        self.package_store.as_ref()
    }

    /// The scripts a bundle of packages uses.
    pub fn bundle_tools(&self) -> &dyn crate::system::BundleTools {
        self.bundle_tools.as_ref()
    }

    /// The scripts a removal of a package uses.
    pub fn package_tools(&self) -> &dyn crate::system::PackageTools {
        self.package_tools.as_ref()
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
}
