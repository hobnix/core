//! The operations on the apps (the recipes that are installed): what they declare about their health and, later, their lifecycle.

mod health;
#[cfg(test)]
mod tests;

pub(crate) use health::AppsHealth;

use crate::ops::Operation;

/// The operations on the apps.
pub(crate) fn operations() -> Vec<Operation> {
    vec![Operation::read::<AppsHealth>()]
}
