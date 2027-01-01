//! The package manager (`hs sys pkg ...`, scripts/pkg.sh and scripts/pkg.py): its reads, and the install of a package.

pub(crate) mod asset;
pub(crate) mod available;
pub(crate) mod bundle;
pub(crate) mod capabilities;
pub(crate) mod cards;
pub(crate) mod fetch;
pub(crate) mod fit;
pub(crate) mod history;
pub(crate) mod index;
pub(crate) mod install;
pub(crate) mod integrations;
pub(crate) mod list;
pub(crate) mod market;
pub(crate) mod remove;
pub(crate) mod repo;
pub(crate) mod repos;
pub(crate) mod secret;
pub(crate) mod show;
pub(crate) mod states;
pub(crate) mod updates;
mod verified;

use super::Operation;

/// The operations of `hs pkg` that change something.
pub(super) fn changes() -> Vec<Operation> {
    vec![
        Operation::of_change::<fetch::PkgFetch>(),
        Operation::of_change::<bundle::PkgBundle>(),
        Operation::of_change::<remove::PkgRemove>(),
        Operation::of_change::<secret::PkgSecretSet>(),
        Operation::of_change::<repo::add::PkgRepoAdd>(),
        Operation::of_change::<repo::remove::PkgRepoRemove>(),
        Operation::of_change::<install::PkgInstall>(),
        Operation::of_change::<install::update::PkgUpdate>(),
    ]
}

/// The operations of `hs pkg` that only read.
pub(super) fn reads() -> Vec<Operation> {
    vec![
        Operation::read::<list::PkgList>(),
        Operation::read::<asset::PkgAsset>(),
        Operation::read::<show::PkgShow>(),
        Operation::read::<updates::PkgUpdates>(),
        Operation::read::<available::PkgAvailable>(),
        Operation::read::<market::PkgMarket>(),
        Operation::read::<states::PkgStates>(),
        Operation::read::<cards::PkgCards>(),
        Operation::read::<fit::PkgFit>(),
        Operation::read::<integrations::PkgIntegrations>(),
        Operation::read::<history::PkgHistory>(),
        Operation::read::<capabilities::PkgCapabilities>(),
        Operation::read::<index::PkgIndex>(),
        Operation::read::<repos::PkgRepos>(),
    ]
}
