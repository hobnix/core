//! The HTTP routes of the web interface with their tier, one line of routes.jsonl per route (ADR 0039 rules 1 and 2). The reads
//! `GET /api/sys/<words>` are not here: each is an entry of the allowlist, with its own tier (`allow::core_reads`).

use super::Tier;
use crate::{Error, Result};
use serde::Deserialize;

const TABLE: &str = include_str!("routes.jsonl");

/// The HTTP method of a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// `GET`.
    Get,
    /// `POST`.
    Post,
}

/// One route.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// Its method.
    pub method: Method,
    /// Its path; `{name}` stands for the rest the route reads.
    pub path: String,
    /// Whether its shape is a promise; a route without one does not load.
    pub tier: Tier,
    /// The api-level that made it public.
    #[serde(default)]
    pub since: Option<u32>,
    /// What it is for.
    pub summary: String,
}

/// The routes, in the order of routes.jsonl.
///
/// # Errors
/// `Failed` when a line is not a route, or a public route has no `since`.
pub fn routes() -> Result<Vec<Route>> {
    TABLE
        .lines()
        .map(|line| {
            let route: Route = serde_json::from_str(line)
                .map_err(|error| Error::failed(format!("routes.jsonl: {error}")))?;
            if (route.tier == Tier::Public) != route.since.is_some() {
                return Err(Error::failed(format!(
                    "routes.jsonl: {}: a public route has `since`, an internal one none",
                    route.path
                )));
            }
            Ok(route)
        })
        .collect()
}
