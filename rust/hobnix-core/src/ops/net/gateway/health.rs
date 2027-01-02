//! `gateway health`: always six lines `id state fix detail reason`.

use super::certs::{self, Certificate};
use super::row;
use super::server::Server;
use crate::health::certificate_seconds;
use crate::jobs::timestamp::civil_from_days;

/// A certificate that runs out within these days is a warning.
const WARN_DAYS: i64 = 14;

struct Check {
    id: &'static str,
    state: &'static str,
    fix: &'static str,
    detail: String,
    reason: String,
}

fn check(id: &'static str, state: &'static str, detail: &str, reason: impl Into<String>) -> Check {
    // the setup step that helps, only for a warning or a failure
    let fix = match (state, id) {
        ("warn" | "fail", "reach") => "connect",
        ("warn" | "fail", "cert") => "certs",
        ("warn" | "fail", "dns") => "domain",
        ("warn" | "fail", "auth") => "auth",
        _ => "-",
    };
    Check {
        id,
        state,
        fix,
        detail: detail.to_string(),
        reason: reason.into(),
    }
}

pub(super) fn lines(server: &Server<'_>) -> String {
    let tunnel = server.public_port("tunnel");
    let mode = server.public_proxy(&tunnel);
    let checks = [
        setup(server),
        running(server, &tunnel),
        reach(server, &mode),
        certificates(server),
        dns(server),
        auth(server, &mode),
    ];
    let mut lines = String::new();
    for one in checks {
        let fields = [one.id, one.state, one.fix, &one.detail, &one.reason];
        row(&mut lines, &fields);
    }
    lines
}

fn setup(server: &Server<'_>) -> Check {
    let proxy = server.host.gateway().reverse_proxy().unwrap_or_default();
    if proxy == "zoraxy" {
        let reason = "Public routes are managed by Zoraxy: no guided setup.";
        return check("setup", "off", "zoraxy", reason);
    }
    let detail = if proxy.is_empty() { "traefik" } else { &proxy };
    check("setup", "ok", detail, "Traefik serves the routes.")
}

fn running(server: &Server<'_>, tunnel: &str) -> Check {
    let state = server.unit_state();
    let https = server.public_port("https");
    let http = server.public_port("http");
    let taken = ["80", &https, &http, tunnel]
        .into_iter()
        .filter(|port| *port != "0")
        .find_map(|port| {
            let owner = server.port_owner(port);
            (owner != "free" && owner != "traefik")
                .then(|| format!("Port {port} is held by {owner}."))
        });
    if state != "active" {
        check("running", "fail", &state, format!("Traefik is {state}."))
    } else if let Some(reason) = taken {
        check("running", "fail", "ports", reason)
    } else {
        let reason = "Traefik is active and holds its ports.";
        check("running", "ok", &state, reason)
    }
}

/// The three digits of an answer, `000` for none.
fn code(server: &Server<'_>, host: &str) -> String {
    let said = server.host.gateway().http_code(&format!("https://{host}/"));
    let said = said.trim_end_matches('\n');
    let is_code = said.len() == 3 && said.bytes().all(|byte| byte.is_ascii_digit());
    if is_code { said } else { "000" }.to_string()
}

fn reach(server: &Server<'_>, mode: &str) -> Check {
    if mode == "off" {
        let reason = "No public route is served by this gateway.";
        return check("reach", "off", "-", reason);
    }
    let routes = server.files.public_routes();
    let Some([host, ..]) = routes.first() else {
        return check("reach", "warn", "-", "No public route yet.");
    };
    let code = code(server, host);
    let way = if mode.contains("tunnel") {
        "tunnel"
    } else {
        "direct"
    };
    let is_dead = code == "000" || code == "530" || code.strip_prefix("52").is_some();
    if !is_dead {
        let reason = format!("{host} answered {code} ({way}).");
        check("reach", "ok", &code, reason)
    } else if way == "tunnel" {
        let reason = format!("The tunnel does not answer ({host}).");
        check("reach", "fail", &code, reason)
    } else if code == "000" {
        let reason = format!(
            "No answer from inside; the router may not loop back: try from a phone ({host})."
        );
        check("reach", "warn", &code, reason)
    } else {
        let reason = format!("{host} answered {code} ({way}).");
        check("reach", "fail", &code, reason)
    }
}

/// The last line of the journal that names an ACME error, cut to 120 characters.
fn acme_error(server: &Server<'_>) -> Option<String> {
    let journal = server.host.gateway().journal();
    let line = journal.lines().rfind(|line| {
        let lower = line.to_ascii_lowercase();
        lower.contains("acme") && (lower.contains("error") || lower.contains("unable"))
    })?;
    Some(line.replace('\t', " ").chars().take(120).collect())
}

fn certificates(server: &Server<'_>) -> Check {
    if server.acme_mode() == "off" {
        return check("cert", "off", "-", "Own certificates are off.");
    }
    let mut found = certs::all(server);
    found.truncate(5);
    if found.is_empty() {
        return check("cert", "warn", "-", "No host is served directly yet.");
    }
    let missing = |one: &&Certificate| one.state == "default" || one.state == "none";
    if let Some(one) = found.iter().find(missing) {
        let reason = acme_error(server).unwrap_or_else(|| {
            "No certificate yet: is port 443 forwarded and does the name point here?".to_string()
        });
        return check("cert", "fail", one.state, reason);
    }
    let least = found
        .iter()
        .filter_map(|one| certificate_seconds(&one.until))
        .min();
    let day = least.map_or_else(
        || "-".to_string(),
        |seconds| {
            let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
            format!("{year:04}-{month:02}-{day:02}")
        },
    );
    let now = server.host.gateway().now();
    let runs_out = least.is_some_and(|seconds| (seconds - now) / 86_400 < WARN_DAYS);
    if found.iter().any(|one| one.state == "staging") {
        let reason = "The certificates come from the Let's Encrypt test service.";
        check("cert", "warn", "staging", reason)
    } else if runs_out {
        let reason = format!("A certificate runs out within 14 days ({day}).");
        check("cert", "warn", &day, reason)
    } else {
        let reason = format!("All certificates are valid until {day} or later.");
        check("cert", "ok", &day, reason)
    }
}

fn dns(server: &Server<'_>) -> Check {
    let wildcard = server.wildcard();
    let unresolved = certs::direct_hosts(server)
        .into_iter()
        .find(|host| server.host.gateway().resolve(host).trim().is_empty());
    if let Some(host) = unresolved {
        let reason = format!("{host} does not resolve.");
        return check("dns", "fail", &host, reason);
    }
    let Some(domain) = &server.domain else {
        return check("dns", "warn", "-", "No AD realm: no local names.");
    };
    if wildcard == "ok" {
        let reason = "The wildcard record and every direct host resolve.";
        check("dns", "ok", wildcard, reason)
    } else {
        let reason = format!("The wildcard record *.{domain} is {wildcard}.");
        check("dns", "fail", wildcard, reason)
    }
}

/// The first public host whose service has a login must ask for it.
fn auth(server: &Server<'_>, mode: &str) -> Check {
    let host = server
        .files
        .public_hosts()
        .into_iter()
        .find(|public| {
            let mut kinds = public.specs.iter().filter_map(|spec| spec.first());
            kinds.any(|kind| kind == "auth")
        })
        .map(|public| public.host)
        .filter(|_| mode != "off");
    let Some(host) = host else {
        return check("auth", "off", "-", "No public service asks for a login.");
    };
    let code = code(server, &host);
    let three_hundred = code.strip_prefix("30").is_some();
    if three_hundred || code == "401" {
        let reason = format!("{host} asks for a login.");
        check("auth", "ok", &code, reason)
    } else if code == "200" {
        let reason = format!("{host} answered without a login.");
        check("auth", "fail", &code, reason)
    } else if code == "000" || code.strip_prefix('5').is_some() {
        let reason = format!("The login service does not answer ({host}).");
        check("auth", "fail", &code, reason)
    } else {
        let reason = format!("{host} answered {code}: not the login page.");
        check("auth", "warn", &code, reason)
    }
}
