//! The only code of the core that starts a program, reads a kernel file or reaches a socket of another service (ADR 0036 SA1).
//!
//! There is one trait per system, with a real adapter and, for tests, a fake. [`Host`] holds one of each and is built once from
//! [`Config`], the only place that reads the environment (SA3). The adapters use the system's own tools (SA9):
//!
//! - [`Systemd`]: `systemctl is-active`, which answers with one word of text; `systemd-run` and `systemctl stop`, which answer
//!   with their exit code; `busctl monitor --json=short`, followed line by line, for the state changes of the units.
//! - [`Kernel`]: the files under `/proc` and `/dev`.
//! - [`ResticPrune`]: the restic calls of `hs backup prune` (unlock, forget and prune).
//! - [`ResticRestorer`]: `restic restore` of `hs backup restore`.
//! - [`DiskTree`]: `lsblk -J` of one disk, for the safety check of `hs backup init`.
//! - [`ResticRead`]: `restic snapshots` and `restic find` of a local repository.
//! - [`Zfs`]: `zfs list`, which answers with the bytes a dataset uses.
//! - [`FolderSizes`]: `du -sb`, which answers with the apparent bytes of a folder.
//! - [`VolumeTools`]: `incus query`, `mount`, `umount`, `restic backup` and the mount table of the volume backup.
//! - [`Changelog`]: the entry files of `docs/changelog` and the guides they point to.
//! - [`Git`]: `git`, read only, as the owner of the checkout.
//! - [`Parts`]: the folders of the optional parts and the file of the capabilities the system was built with.
//! - [`FirstRun`]: `first-run.json`, the state of the first setup and the wizard after it.
//! - [`NetCards`]: `/sys/class/net` and `ip`, which say which network cards there are and which address `br0` has.
//! - [`NetReads`]: the cards, routes, addresses, one name lookup and the byte counters that the network reads report.
//! - [`Accounts`]: `pdbedit` and `getent` for the users and groups of a server without a domain.
//! - [`Machine`]: `machine.toml`, `ssh-keygen` and `journalctl` for the SSH keys and the login of this session.
//! - [`Scripts`]: the bash scripts the core still calls, which answer with lines of text.
//! - [`Incus`]: the `incus` client, which answers with JSON.
//! - [`Journal`]: `journalctl`, which answers with the lines of the journal.
//! - [`run_with_stdin`]: the programs the sign-in asks, which read a password on their input and answer with a line or an exit code.
//! - [`socket`]: the datagrams to the web server, to `hobnixd` and to systemd's notify socket, and the poke socket of `hobnixd`.
//!
//! Every program is started by one runner (SA6, module `process`); a program that is followed line by line has a handle of its own
//! ([`LineFollower`], SA7).

mod accounts;
mod admin;
mod bundle_tools;
mod capacity_probe;
mod changelog;
mod config;
mod dc;
mod disk_reads;
mod disk_tree;
mod docker_state;
mod error;
mod expiry;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod first_run;
mod flock;
mod folder_sizes;
mod follow;
mod gateway;
mod git;
mod handoff;
mod health_state;
mod helper;
mod incus;
mod incus_query;
mod incus_reads;
mod iso;
mod iso_probe;
mod journal;
mod kernel;
mod lookups;
mod machine;
mod net_cards;
mod net_reads;
mod notify_channels;
mod notify_providers;
mod notify_route;
mod open_flags;
mod package_catalog;
mod package_folder;
mod package_store;
mod package_tools;
mod packages;
mod parts;
mod pool_layout;
mod presets;
mod probe;
mod process;
mod program;
mod proxy;
mod recipes;
mod restic_prune;
mod restic_read;
mod restic_restore;
mod scripts;
mod sensors;
mod service_files;
mod share_acls;
mod shells;
mod shlex;
pub mod socket;
mod state_db;
pub mod state_put;
mod status_reads;
mod storage_pools;
mod storage_probe;
mod systemd;
mod tokens;
mod unifi;
mod ups;
mod volumes;
mod writable;
mod zfs;

pub use accounts::{Accounts, PassdbAccount, SharedGroup, UsersBackend};
pub use admin::Admin;
pub use bundle_tools::{BundleTools, VendorSource};
pub use capacity_probe::{CapacityKnobs, CapacityProbe, WearEntry};
pub use changelog::Changelog;
pub use config::Config;
pub use dc::Dc;
pub use disk_reads::{DiskRead, DiskReads};
pub use disk_tree::DiskTree;
pub use docker_state::{DockerState, TokenFile};
pub use error::{SystemError, SystemErrorKind, SystemName};
pub use expiry::Expiry;
pub use first_run::{FirstRun, Wizard};
pub use flock::FlockMode;
pub use folder_sizes::FolderSizes;
pub use follow::{Followed, LINE_LIMIT, LineFollower};
pub use gateway::Gateway;
pub use git::{Git, Revision};
pub use handoff::hand_off;
pub use health_state::{HealthState, MarkerFile, MitigationMarks};
pub use helper::{HELPER_OUTPUT_LIMIT, HelperOutput, run_with_stdin};
pub use incus::{Incus, Instance, InstanceType};
pub use incus_reads::{Graphics, IncusReads, Profile, ProfileNic, Snapshot};
pub use iso::{Iso, IsoImage, SourceFile};
pub use journal::Journal;
pub(crate) use kernel::os_random;
pub use kernel::{Kernel, host_name};
pub use lookups::Lookups;
pub use machine::Machine;
pub(crate) use machine::edit::{EditError, emit, float_of};
pub use net_cards::NetCards;
pub use net_reads::NetReads;
pub use notify_channels::SettingsCheck;
pub use notify_channels::{
    Channel, ChannelSource, Delivery, NotifyChannels, ProviderAnswer, SendAnswer,
};
pub use notify_providers::{NotifyProviders, ProviderInfo};
pub use notify_route::NotifyRoute;
pub(crate) use open_flags::OPEN_FLAGS;
pub use package_catalog::{
    CatalogRepository, Catalogued, Offer, PackageCatalog, RemoteRepository, Synced, Verdict,
    first_published, older_versions,
};
pub use package_folder::{PackageFolders, PackagePin};
pub use package_store::{PackageRecord, PackageStore};
pub use package_tools::{KeptSecret, PackageTools, SecretFacts};
pub use packages::{ApiLevels, InstalledCopy, PackageFile, Packages, RepositoryFiles};
pub use parts::{Overlay, PartFolder, Parts, Switch};
pub use pool_layout::PoolLayout;
pub use presets::{PresetFile, Presets};
pub use probe::Probe;
pub use proxy::{KeyFile, ProviderQuestion, Proxy};
pub use recipes::{RecipeFolder, Recipes};
pub use restic_prune::{ResticPrune, Retention};
pub use restic_read::ResticRead;
pub use restic_restore::{ResticRestorer, RestoreCall};
pub use scripts::{
    JobSpec, LiveRead, ProgramAnswer, ProgramCall, Push, Scripts, StageAnswer, StageCheck,
    SysChange, UpdateFacts,
};
pub use sensors::{Chip, Reading, ReadingKind, Sensors};
pub use service_files::{ServiceFile, ServiceFiles};
pub use share_acls::ShareAcls;
pub use shells::{Shell, ShellSignal, ShellTool, Shells};
pub use state_db::{DiskRow, DiskState, RatedRow, StateDb};
pub use status_reads::{StatusRead, StatusReads};
pub use storage_pools::{StoragePool, StoragePools};
pub use storage_probe::{ProbeAnswer, SnapraidFiles, StorageProbe, Tool};
pub(crate) use systemd::is_credential_name;
pub use systemd::{
    ActiveState, JobUnit, StartReport, Systemd, UnitCredential, UnitName, UnitState,
};
pub use tokens::{TokenRequest, Tokens};
pub use unifi::{Unifi, UnifiAnswer, UnifiFile, UnifiList};
pub use ups::Ups;
pub use volumes::{ResticBackup, ResticRepository, ResticRestore, VolumeTools};
pub use zfs::Zfs;

mod host;
pub use host::Host;
