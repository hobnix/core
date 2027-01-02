//! The `with_*` builders of [`Host`]: one adapter swapped for a fake, for tests (ADR 0036 SA3).

use super::Host;
use crate::system::{
    Accounts, CapacityProbe, Changelog, DiskReads, DiskTree, Expiry, FirstRun, FolderSizes, Git,
    HealthState, Incus, Journal, Lookups, Machine, NetCards, NotifyChannels, NotifyProviders,
    NotifyRoute, PackageCatalog, PackageFolders, PackageStore, Packages, Parts, PoolLayout,
    ResticPrune, ResticRead, ResticRestorer, Sensors, ShareAcls, Shells, StateDb, StatusReads,
    StorageProbe, Ups, Zfs,
};
use std::path::PathBuf;

impl Host {
    /// The same bundle with this Incus.
    #[must_use]
    pub fn with_incus(self, incus: Box<dyn Incus>) -> Host {
        Host { incus, ..self }
    }

    /// The same bundle with these lists of names.
    #[must_use]
    pub fn with_lookups(self, lookups: Box<dyn Lookups>) -> Host {
        Host { lookups, ..self }
    }

    /// The same bundle with this changelog.
    #[must_use]
    pub fn with_changelog(self, changelog: Box<dyn Changelog>) -> Host {
        Host { changelog, ..self }
    }

    /// The same bundle with this Git checkout.
    #[must_use]
    pub fn with_git(self, git: Box<dyn Git>) -> Host {
        Host { git, ..self }
    }

    /// The same bundle with these parts.
    #[must_use]
    pub fn with_parts(self, parts: Box<dyn Parts>) -> Host {
        Host { parts, ..self }
    }

    /// The same bundle with these recipes.
    #[must_use]
    pub fn with_recipes(self, recipes: Box<dyn super::super::Recipes>) -> Host {
        Host { recipes, ..self }
    }

    /// The same bundle with this reader of Incus profiles and snapshots.
    #[must_use]
    pub fn with_incus_reads(self, incus_reads: Box<dyn super::super::IncusReads>) -> Host {
        Host {
            incus_reads,
            ..self
        }
    }

    /// The same bundle with this look at an app.
    #[must_use]
    pub fn with_probe(self, probe: Box<dyn super::super::Probe>) -> Host {
        Host { probe, ..self }
    }

    /// The same bundle with these storage pools.
    #[must_use]
    pub fn with_storage_pools(self, storage_pools: Box<dyn super::super::StoragePools>) -> Host {
        Host {
            storage_pools,
            ..self
        }
    }

    /// The same bundle with these shells.
    #[must_use]
    pub fn with_shells(self, shells: Box<dyn Shells>) -> Host {
        Host { shells, ..self }
    }

    /// The same bundle with this domain controller.
    #[must_use]
    pub fn with_dc(self, dc: Box<dyn crate::system::Dc>) -> Host {
        Host { dc, ..self }
    }

    /// The same bundle with these admin facts.
    #[must_use]
    pub fn with_admin(self, admin: Box<dyn crate::system::Admin>) -> Host {
        Host { admin, ..self }
    }

    /// The same bundle with these tokens.
    #[must_use]
    pub fn with_tokens(self, tokens: Box<dyn crate::system::Tokens>) -> Host {
        Host { tokens, ..self }
    }

    /// The same bundle with these accounts.
    #[must_use]
    pub fn with_accounts(self, accounts: Box<dyn Accounts>) -> Host {
        Host { accounts, ..self }
    }

    /// The same bundle with this machine.
    #[must_use]
    pub fn with_machine(self, machine: Box<dyn Machine>) -> Host {
        Host { machine, ..self }
    }

    /// The same bundle with these network cards.
    #[must_use]
    pub fn with_net_cards(self, net_cards: Box<dyn NetCards>) -> Host {
        Host { net_cards, ..self }
    }

    /// The same bundle with these network reads.
    #[must_use]
    pub fn with_net_reads(self, net_reads: Box<dyn super::super::NetReads>) -> Host {
        Host { net_reads, ..self }
    }

    /// The same bundle with this router.
    #[must_use]
    pub fn with_unifi(self, unifi: Box<dyn super::super::Unifi>) -> Host {
        Host { unifi, ..self }
    }

    /// The same bundle with this gateway proxy.
    #[must_use]
    pub fn with_gateway(self, gateway: Box<dyn super::super::Gateway>) -> Host {
        Host { gateway, ..self }
    }

    /// The same bundle with this reverse proxy.
    #[must_use]
    pub fn with_proxy(self, proxy: Box<dyn super::super::Proxy>) -> Host {
        Host { proxy, ..self }
    }

    /// The same bundle with these service descriptions.
    #[must_use]
    pub fn with_service_files(self, service_files: Box<dyn super::super::ServiceFiles>) -> Host {
        Host {
            service_files,
            ..self
        }
    }

    /// The same bundle with this state of the first setup.
    #[must_use]
    pub fn with_first_run(self, first_run: Box<dyn FirstRun>) -> Host {
        Host { first_run, ..self }
    }

    /// The same bundle with this journal.
    #[must_use]
    pub fn with_journal(self, journal: Box<dyn Journal>) -> Host {
        Host { journal, ..self }
    }

    /// The same bundle with this processor and these sensors.
    #[must_use]
    pub fn with_sensors(self, sensors: Box<dyn Sensors>) -> Host {
        Host { sensors, ..self }
    }

    /// The same bundle with these preset files.
    #[must_use]
    pub fn with_presets(self, presets: Box<dyn crate::system::Presets>) -> Host {
        Host { presets, ..self }
    }

    /// The same bundle with this ISO library.
    #[must_use]
    pub fn with_iso(self, iso: Box<dyn crate::system::Iso>) -> Host {
        Host { iso, ..self }
    }

    /// The same bundle with this state of Docker.
    #[must_use]
    pub fn with_docker_state(self, docker_state: Box<dyn crate::system::DockerState>) -> Host {
        Host {
            docker_state,
            ..self
        }
    }

    /// The same bundle with this list of expiry dates.
    #[must_use]
    pub fn with_expiry(self, expiry: Box<dyn Expiry>) -> Host {
        Host { expiry, ..self }
    }

    /// The same bundle with this UPS.
    #[must_use]
    pub fn with_ups(self, ups: Box<dyn Ups>) -> Host {
        Host { ups, ..self }
    }

    /// The same bundle with these notification providers.
    #[must_use]
    pub fn with_notify_providers(self, notify_providers: Box<dyn NotifyProviders>) -> Host {
        Host {
            notify_providers,
            ..self
        }
    }

    /// The same bundle with these notification channels.
    #[must_use]
    pub fn with_notify_channels(self, notify_channels: Box<dyn NotifyChannels>) -> Host {
        Host {
            notify_channels,
            ..self
        }
    }

    /// The same bundle with this state of the health check.
    #[must_use]
    pub fn with_health_state(self, health_state: Box<dyn HealthState>) -> Host {
        Host {
            health_state,
            ..self
        }
    }

    /// The same bundle with this layout of the pools.
    #[must_use]
    pub fn with_pool_layout(self, pool_layout: Box<dyn PoolLayout>) -> Host {
        Host {
            pool_layout,
            ..self
        }
    }

    /// The same bundle with these questions about storage.
    #[must_use]
    pub fn with_storage_probe(self, storage_probe: Box<dyn StorageProbe>) -> Host {
        Host {
            storage_probe,
            ..self
        }
    }

    /// The same bundle with these folder sizes.
    #[must_use]
    pub fn with_folder_sizes(self, folder_sizes: Box<dyn FolderSizes>) -> Host {
        Host {
            folder_sizes,
            ..self
        }
    }

    /// The same bundle with this ZFS.
    #[must_use]
    pub fn with_zfs(self, zfs: Box<dyn Zfs>) -> Host {
        Host { zfs, ..self }
    }

    /// The same bundle with this restic.
    #[must_use]
    pub fn with_restic(self, restic: Box<dyn ResticRead>) -> Host {
        Host { restic, ..self }
    }

    /// The same bundle with this restic for `hs backup prune`.
    #[must_use]
    pub fn with_restic_prune(self, restic_prune: Box<dyn ResticPrune>) -> Host {
        Host {
            restic_prune,
            ..self
        }
    }

    /// The same bundle with this restic for `hs backup restore`.
    #[must_use]
    pub fn with_restic_restorer(self, restic_restore: Box<dyn ResticRestorer>) -> Host {
        Host {
            restic_restore,
            ..self
        }
    }

    /// The same bundle with this `lsblk`.
    #[must_use]
    pub fn with_disk_tree(self, disk_tree: Box<dyn DiskTree>) -> Host {
        Host { disk_tree, ..self }
    }

    /// The same bundle with these capacity questions.
    #[must_use]
    pub fn with_capacity_probe(self, capacity_probe: Box<dyn CapacityProbe>) -> Host {
        Host {
            capacity_probe,
            ..self
        }
    }

    /// The same bundle with these disk reads.
    #[must_use]
    pub fn with_disk_reads(self, disk_reads: Box<dyn DiskReads>) -> Host {
        Host { disk_reads, ..self }
    }

    /// The same bundle with these sources of the Overview.
    #[must_use]
    pub fn with_status_reads(self, status_reads: Box<dyn StatusReads>) -> Host {
        Host {
            status_reads,
            ..self
        }
    }

    /// The same bundle with these routing facts.
    #[must_use]
    pub fn with_notify_route(self, notify_route: Box<dyn NotifyRoute>) -> Host {
        Host {
            notify_route,
            ..self
        }
    }

    /// The same bundle with this catalog of the package repositories.
    #[must_use]
    pub fn with_package_catalog(self, package_catalog: Box<dyn PackageCatalog>) -> Host {
        Host {
            package_catalog,
            ..self
        }
    }

    /// The same bundle with these files of the packages.
    #[must_use]
    pub fn with_package_folders(self, package_folders: Box<dyn PackageFolders>) -> Host {
        Host {
            package_folders,
            ..self
        }
    }

    /// The same host with these scripts of a bundle.
    #[must_use]
    pub fn with_bundle_tools(self, bundle_tools: Box<dyn crate::system::BundleTools>) -> Host {
        Host {
            bundle_tools,
            ..self
        }
    }

    /// The same host with these scripts of a removal.
    #[must_use]
    pub fn with_package_tools(self, package_tools: Box<dyn crate::system::PackageTools>) -> Host {
        Host {
            package_tools,
            ..self
        }
    }

    /// The same bundle with another [`PackageStore`].
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn with_package_store(self, package_store: Box<dyn PackageStore>) -> Host {
        Host {
            package_store,
            ..self
        }
    }

    /// The same bundle with these package manifests.
    #[must_use]
    pub fn with_packages(self, packages: Box<dyn Packages>) -> Host {
        Host { packages, ..self }
    }

    /// The same bundle with this state database.
    #[must_use]
    pub fn with_state_db(self, state_db: Box<dyn StateDb>) -> Host {
        Host { state_db, ..self }
    }

    /// The same bundle with these share ACLs.
    #[must_use]
    pub fn with_share_acls(self, share_acls: Box<dyn ShareAcls>) -> Host {
        Host { share_acls, ..self }
    }

    /// The same bundle, poking `hobnixd` at this socket.
    #[must_use]
    pub fn with_daemon_socket(self, path: PathBuf) -> Host {
        Host {
            daemon_socket: Some(path),
            ..self
        }
    }
}
