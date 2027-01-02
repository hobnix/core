//! The reads of the gateway proxy: `gateway status`, `routes`, `certs` and `health` (`--status` and so on of scripts/gateway.sh). The
//! setup and every change of the routes stay in the scripts.

use super::{CALLERS, NetRows, row};
use crate::Result;
use crate::ops::{Declaration, Field, NoInput, Read, Role, Target};
use crate::system::Host;

mod certs;
mod files;
mod health;
mod routes;
mod server;

use server::Server;
pub(super) use server::local_domain;

/// A read of the gateway: its name, summary and the function that makes its lines.
macro_rules! gateway_read {
    ($type:ident, $name:literal, $summary:literal, $lines:path) => {
        #[doc = concat!("The operation `", $name, "`.")]
        pub(crate) struct $type;

        impl Read for $type {
            type Input = NoInput;
            type Output = NetRows;

            const DECLARATION: Declaration = Declaration {
                name: $name,
                summary: $summary,
                role: Role::Admin,
                callers: CALLERS,
            };
            const FIELDS: &'static [Field] = &[];

            fn targets(_input: &NoInput) -> Vec<Target> {
                Vec::new()
            }

            fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
                Ok(NetRows($lines(&Server::new(host)?)))
            }
        }
    };
}

gateway_read!(
    Status,
    "gateway status",
    "The gateway proxy: service, ports, domain, wildcard and counts",
    status
);
gateway_read!(
    Routes,
    "gateway routes",
    "Every route of the gateway proxy",
    routes::lines
);
gateway_read!(
    Certs,
    "gateway certs",
    "The certificate of each directly served host",
    certs::lines
);
gateway_read!(
    Health,
    "gateway health",
    "Six checks of the gateway proxy",
    health::lines
);

/// `key TAB value`, in the order of the script.
fn status(server: &Server<'_>) -> String {
    let https = server.public_port("https");
    let http = server.public_port("http");
    let tunnel = server.public_port("tunnel");
    let off = |port: &str| {
        if port == "0" {
            "off".to_string()
        } else {
            port.to_string()
        }
    };
    let holder = |port: &str| {
        if port == "0" {
            "-".to_string()
        } else {
            server.port_owner(port)
        }
    };
    let count = |number: usize| number.to_string();
    let domain = server.domain.clone().unwrap_or_else(|| "-".to_string());
    let rows = [
        ("service", server.unit_state()),
        ("port80", server.port_owner("80")),
        ("public_https", off(&https)),
        ("public_http", off(&http)),
        ("port_public_https", holder(&https)),
        ("port_public_http", holder(&http)),
        ("public_tunnel", off(&tunnel)),
        ("port_public_tunnel", holder(&tunnel)),
        ("domain", domain),
        ("wildcard", server.wildcard().to_string()),
        ("local_routes", count(server.files.local_routes().len())),
        ("passthrough", count(server.files.passthrough().len())),
        ("public_routes", count(server.files.public_routes().len())),
        ("public_proxy", server.public_proxy(&tunnel)),
        ("acme", server.acme_mode().to_string()),
        ("unmanaged", count(server.files.unmanaged().len())),
        ("webui", server.webui_url()),
        ("direct", server.direct_url()),
    ];
    let mut lines = String::new();
    for (key, value) in rows {
        row(&mut lines, &[key, &value]);
    }
    lines
}
