//! The allowlists of the web interface as data (ADR 0037 rule 17, ADR 0039 rules 1 and 2): `READS` and `CHANGES` of
//! scripts/web-serve.py with the tier of each entry, and the entries packages declare. Who may call an entry is not here: the role of
//! its `hs sys` row is in scripts/lib/sys-roles.tsv (one source); a package entry adds its own role.
//!
//! While scripts/web-serve.py keeps its copy, tests/web-allow-parity.sh compares the two.

mod changes;
mod package;
mod pattern;
mod reads;

pub use changes::{Area, Changes, Entry, Hit, Opt, Options};
pub use package::{
    ChangeDeclaration, OptionDeclaration, PackageAllow, PackageRead, PackageWeb, ReadDeclaration,
    load,
};
pub use pattern::Pattern;
pub use reads::{
    Cache, CoreRead, CoreTopic, Kind, Query, Read, Reads, Topic, core_reads, core_topics,
};

#[cfg(test)]
mod tests;
