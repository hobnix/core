//! "Install these packages and switch them on" (`visit` of `scripts/lib/bundle-resolve.sh`): what a package requires goes in front
//! of it, installed, or switched on when it is a part already. Pure: the inputs are read by the caller.

use super::super::install::refused;
use crate::Result;
use crate::ops::parts::list::PartRow;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One offered capability package (a line of `pkg capabilities`).
#[derive(Debug)]
pub(super) struct Offer {
    pub(super) name: String,
    pub(super) repository: String,
    pub(super) version: String,
    pub(super) is_installed: bool,
    pub(super) requires: Vec<String>,
}

impl Offer {
    /// `name repository version installed state requires title`, tab separated, `-` for an empty field.
    pub(super) fn from_line(line: &str) -> Option<Offer> {
        let mut fields = line.split('\t');
        let name = fields.next()?.to_string();
        let repository = fields.next()?.to_string();
        let version = fields.next()?.to_string();
        let is_installed = fields.next()? != "-";
        let _state = fields.next()?;
        let requires = fields
            .next()?
            .split(',')
            .filter(|need| *need != "-" && !need.is_empty())
            .map(str::to_string)
            .collect();
        Some(Offer {
            name,
            repository,
            version,
            is_installed,
            requires,
        })
    }
}

/// What the order is made from.
#[derive(Debug)]
pub(super) struct Inputs {
    pub(super) offers: Vec<Offer>,
    /// The repositories the person added: their packages are installed one by one.
    pub(super) added: BTreeSet<String>,
    pub(super) parts: BTreeMap<String, PartRow>,
    /// The list `capabilities` of machine.toml.
    pub(super) listed: Vec<String>,
}

/// A package to install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fetch {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) repository: String,
}

/// What to do, in order.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Order {
    pub(crate) install: Vec<Fetch>,
    pub(crate) enable: Vec<String>,
    /// Why a package that was not asked for is in it.
    pub(crate) why: Vec<String>,
}

struct Walk<'a> {
    inputs: &'a Inputs,
    order: Order,
    done: BTreeSet<String>,
    busy: BTreeSet<String>,
}

fn no(code: &str, reason: String) -> crate::Error {
    refused(Some(code), reason)
}

impl Walk<'_> {
    fn is_on(&self, name: &str) -> bool {
        self.inputs.parts.get(name).is_some_and(|part| part.is_on)
            || self.inputs.listed.iter().any(|listed| listed == name)
    }

    fn visit(&mut self, name: &str, by: Option<&str>) -> Result<()> {
        if self.done.contains(name) {
            return Ok(());
        }
        if !self.busy.insert(name.to_string()) {
            return Err(no(
                "pkg.require-circle",
                format!("the packages require each other in a circle ({name})"),
            ));
        }
        let inputs = self.inputs;
        let mut offers = inputs.offers.iter().filter(|offer| offer.name == name);
        match (offers.next(), offers.next()) {
            (Some(_), Some(_)) => {
                return Err(no(
                    "pkg.ambiguous",
                    format!(
                        "{name} is in more than one repository: install it with hs pkg install {name} --repo <repo>"
                    ),
                ));
            }
            (Some(offer), None) => self.offered(offer, by)?,
            (None, _) => self.part(name, by)?,
        }
        self.busy.remove(name);
        self.done.insert(name.to_string());
        Ok(())
    }

    fn offered(&mut self, offer: &Offer, by: Option<&str>) -> Result<()> {
        let name = offer.name.as_str();
        if self.inputs.added.contains(&offer.repository) {
            return Err(no(
                "pkg.added-repo",
                format!(
                    "{name} comes from a repository you added: install it from the Marketplace"
                ),
            ));
        }
        for need in &offer.requires {
            self.visit(need, Some(name))?;
        }
        if !offer.is_installed {
            self.order.install.push(Fetch {
                name: name.to_string(),
                version: offer.version.clone(),
                repository: offer.repository.clone(),
            });
            if let Some(by) = by {
                let why = format!("also install {name}: {by} requires it");
                self.order.why.push(why);
            }
        }
        if !self.is_on(name) {
            self.order.enable.push(name.to_string());
        }
        Ok(())
    }

    /// A package no repository offers: a part the server has already, or nothing.
    fn part(&mut self, name: &str, by: Option<&str>) -> Result<()> {
        let Some(part) = self.inputs.parts.get(name) else {
            return Err(match by {
                Some(by) => no(
                    "pkg.require-missing",
                    format!(
                        "{by} requires {name}, which this server does not have and no repository offers (hs pkg fetch reads them again)"
                    ),
                ),
                None => no(
                    "pkg.unknown",
                    format!(
                        "There is no capability package {name} in the repositories (fetch them again first)."
                    ),
                ),
            });
        };
        if self.is_on(name) {
            return Ok(());
        }
        if !part.is_switchable {
            let by = by.unwrap_or_default();
            return Err(no(
                "pkg.role-part",
                format!("{by} requires {name}, which follows the role of this server"),
            ));
        }
        self.order.enable.push(name.to_string());
        if let Some(by) = by {
            let why = format!("also switch on {name}: {by} requires it");
            self.order.why.push(why);
        }
        Ok(())
    }
}

/// The order for `picked`, or why there is none.
pub(super) fn order(picked: &[String], inputs: &Inputs) -> Result<Order> {
    let mut walk = Walk {
        inputs,
        order: Order::default(),
        done: BTreeSet::new(),
        busy: BTreeSet::new(),
    };
    for name in picked {
        walk.visit(name, None)?;
    }
    Ok(walk.order)
}
