//! The dashboard tiles (#1433 step 4, `_board` of scripts/web-serve.py): `GET /api/board` for the page `/dashboard` and the Services page.
//! Only while the dashboard variant is the web one. A session always works; without one the setting `dashboardOpen`, and a client on
//! the home network or the tailnet, are needed (the Host header was checked by the web role for every request). The tiles and their
//! numbers are two reads of the house, shown to a visitor who may have no account: nothing else of the server is.

use super::auth::Signin;
use super::auth::features::FeatureSettings;
use super::page::{PagePlaces, runtime_setting};
use super::reads::ReadStore;
use hobnix_core::api::socket::{BoardRequest, ChangeOutcome};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

/// The file that says whether the Incus page is on (`HS_INCUS_UI_FILE`).
const INCUS_UI_FILE: &str = "/etc/hs/incus-ui";
/// The most numbers one tile shows.
const STATS_PER_TILE: usize = 3;

fn answer(code: u16, body: Value) -> ChangeOutcome {
    ChangeOutcome::Answer { code, body }
}

fn refused(code: u16, error: &str) -> ChangeOutcome {
    answer(code, json!({ "error": error }))
}

/// True for an address of the home network, Tailscale or this machine; false for anything that is no address (`private_client`).
pub fn is_private_client(address: &str) -> bool {
    let trimmed = address.trim();
    let stripped = if trimmed.len() >= 7
        && trimmed
            .get(..7)
            .is_some_and(|start| start.eq_ignore_ascii_case("::ffff:"))
    {
        trimmed.get(7..).unwrap_or_default()
    } else {
        trimmed
    };
    match stripped
        .split('%')
        .next()
        .unwrap_or_default()
        .parse::<IpAddr>()
    {
        Ok(IpAddr::V4(v4)) => private_v4(v4),
        Ok(IpAddr::V6(v6)) => private_v6(v6),
        Err(_) => false,
    }
}

fn private_v4(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 10
        || first == 127
        || (first == 172 && (16..=31).contains(&second))
        || (first == 192 && second == 168)
        || (first == 100 && (64..=127).contains(&second))
}

fn private_v6(address: Ipv6Addr) -> bool {
    let first = address.segments().first().copied().unwrap_or_default();
    address == Ipv6Addr::LOCALHOST || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
}

/// A cell of a row, or `""` when the row is shorter.
fn cell(row: &[String], index: usize) -> &str {
    row.get(index).map_or("", String::as_str)
}

/// `-` is an empty field of a tab separated line; `other` stands in for it when the column has a default.
fn dash<'a>(text: &'a str, other: &'a str) -> &'a str {
    if text == "-" { other } else { text }
}

/// One tile before its numbers.
struct Tile {
    service: String,
    group: String,
    title: String,
    href: String,
    description: String,
    icon: String,
    stats: Vec<Value>,
}

impl Tile {
    fn of(row: &[String]) -> Tile {
        Tile {
            service: dash(cell(row, 5), "").to_owned(),
            group: dash(cell(row, 0), "Other").to_owned(),
            title: cell(row, 1).to_owned(),
            href: cell(row, 2).to_owned(),
            description: dash(cell(row, 3), "").to_owned(),
            icon: dash(cell(row, 4), "").to_owned(),
            stats: Vec::new(),
        }
    }

    fn json(self) -> Value {
        json!({
            "service": self.service,
            "group": self.group,
            "title": self.title,
            "href": self.href,
            "description": self.description,
            "icon": self.icon,
            "stats": self.stats,
        })
    }
}

/// The tiles from the rows of `services tiles`, each with the (at most three) numbers of `services stats` that are ok.
fn tiles(tile_rows: &[Vec<String>], stat_rows: &[Vec<String>]) -> Vec<Value> {
    let mut tiles: Vec<Tile> = tile_rows.iter().map(|row| Tile::of(row)).collect();
    for row in stat_rows {
        // service, index, label, state, value, unit
        if cell(row, 3) != "ok" || cell(row, 0).is_empty() {
            continue;
        }
        // the last tile of a service holds its numbers, as a dict keyed by the service would
        let Some(tile) = tiles
            .iter_mut()
            .rev()
            .find(|tile| tile.service == cell(row, 0))
        else {
            continue;
        };
        if tile.stats.len() < STATS_PER_TILE {
            tile.stats.push(json!({
                "label": cell(row, 2),
                "value": cell(row, 4),
                "unit": dash(cell(row, 5), ""),
            }));
        }
    }
    tiles.into_iter().map(Tile::json).collect()
}

/// The dashboard.
#[derive(Debug)]
pub struct Board {
    reads: ReadStore,
    features: FeatureSettings,
    page: PagePlaces,
    incus_ui: PathBuf,
}

impl Board {
    /// The dashboard of this installation, reading through `reads`.
    pub fn from_env(reads: ReadStore, page: PagePlaces) -> Board {
        let incus_ui = std::env::var("HS_INCUS_UI_FILE")
            .ok()
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| INCUS_UI_FILE.to_owned());
        Board::new(
            reads,
            FeatureSettings::from_vars(|name| std::env::var(name).ok()),
            page,
            PathBuf::from(incus_ui),
        )
    }

    /// The dashboard with these places.
    pub fn new(
        reads: ReadStore,
        features: FeatureSettings,
        page: PagePlaces,
        incus_ui: PathBuf,
    ) -> Board {
        Board {
            reads,
            features,
            page,
            incus_ui,
        }
    }

    /// The answer to `request`.
    pub fn answer(&self, signin: &Signin, request: &BoardRequest) -> ChangeOutcome {
        let is_web = runtime_setting(&self.page.settings, "dashboard").as_deref() == Some("web");
        let on = self
            .features
            .capabilities(&self.page)
            .iter()
            .any(|name| name == "dashboard");
        if !is_web || !on {
            return refused(404, "the dashboard is not the web one");
        }
        let signed_in = request.credential.as_ref().is_some_and(|credential| {
            signin
                .authenticate(credential, &request.client, false)
                .is_ok()
        });
        if !signed_in {
            let open = runtime_setting(&self.page.settings, "dashboardOpen").unwrap_or_default();
            if !open.eq_ignore_ascii_case("true") {
                return refused(
                    403,
                    "open dashboard is off: hs config set dashboardOpen true",
                );
            }
            if !is_private_client(&request.client) {
                return refused(403, "only from the home network or Tailscale");
            }
        }
        if self.page.is_locked() {
            return answer(
                200,
                json!({"schema": 1, "locked": true, "tiles": [], "incus_ui": false}),
            );
        }
        let (tile_rows, tile_age) = self.reads.rows_of(&["services", "tiles"]);
        let (stat_rows, stat_age) = self.reads.rows_of(&["services", "stats"]);
        let age = tile_age.into_iter().chain(stat_age).max();
        answer(
            200,
            json!({
                "schema": 1,
                "locked": false,
                "age": age,
                "incus_ui": self.incus_ui_on(),
                "tiles": tiles(&tile_rows, &stat_rows),
            }),
        )
    }

    /// Whether the Incus page is on: the first line of the file says `on`; a file that cannot be read means on.
    fn incus_ui_on(&self) -> bool {
        std::fs::read_to_string(&self.incus_ui).map_or(true, |text| {
            text.lines().next().unwrap_or_default().trim() == "on"
        })
    }
}

#[cfg(test)]
mod tests;
