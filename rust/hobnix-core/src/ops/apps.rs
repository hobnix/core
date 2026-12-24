//! The operations on the apps (the recipes that are installed): what they declare about their health and, later, their lifecycle.

mod health;
mod list;
mod policy;
#[cfg(test)]
mod tests;

pub(crate) use health::AppsHealth;
pub(crate) use list::AppsList;
pub(crate) use policy::AppsPolicy;

use crate::ops::Operation;

/// The operations on the apps.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation::read::<AppsHealth>(),
        Operation::read::<AppsList>(),
        Operation::read::<AppsPolicy>(),
    ]
}
