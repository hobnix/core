//! The two lists `ports list` judges by: the ports that are expected to listen and the admin interfaces that must not be behind the proxy.
//! Each is built in and extended by a file of the state folder (`ports-expected`, `ports-admin`).

use crate::events::notify::glob;
use crate::system::Host;

/// `where port|range|*`: DHCP client 68, LLMNR 5355 and the Windows discovery ports 3702 and 5357 are normal.
const EXPECTED: &str = "host 22|host 137|host 138|host 139|host 445|host 5353|host 3702|host 5357|host 8443|host 8444|host 9100|host 9633|\
host 26619|* 22|* 68|* 5355|* 80|* 443|zoraxy 8000|pelican-wings 2022|pelican-wings 8080|docker *|sunshine *|steamos *|dc1 53|dc1 88|\
dc1 135|dc1 137-139|dc1 389|dc1 445|dc1 464|dc1 636|dc1 3268-3269|dc1 49152-65535";

/// `where (glob), port or *, label, severity` (warn = never behind the proxy; info = public on purpose).
const ADMIN: [(&str, &str, &str, &str); 19] = [
    ("host", "8443", "Incus", "warn"),
    ("host", "26619", "WebZFS", "warn"),
    ("host", "9100", "node-exporter", "warn"),
    ("host", "9633", "smartctl-exporter", "warn"),
    ("host", "8444", "Incus metrics", "warn"),
    ("host", "9090", "Prometheus (127.0.0.1 only)", "warn"),
    ("zoraxy", "8000", "Zoraxy admin", "warn"),
    ("docker", "80", "Arcane", "warn"),
    ("monitoring", "*", "Grafana/Prometheus/Loki", "warn"),
    ("uptime-kuma", "*", "Uptime Kuma", "warn"),
    (
        "paperclip",
        "*",
        "Paperclip (its agents run shell commands)",
        "warn",
    ),
    ("homeassistant", "*", "Home Assistant", "warn"),
    ("sunshine", "47990", "Sunshine web UI", "warn"),
    ("sunshine", "8083", "Steam Headless desktop (noVNC)", "warn"),
    (
        "claude-vm",
        "3389",
        "Claude VM Remote Desktop (xrdp)",
        "warn",
    ),
    ("claude-vm", "22", "Claude VM SSH", "warn"),
    ("steamos", "5900", "Steam desktop (VNC)", "warn"),
    ("dc1", "*", "domain controller", "warn"),
    (
        "pelican-panel",
        "*",
        "Pelican Panel (public on purpose, but /admin must have its own protection)",
        "info",
    ),
];

struct Admin {
    place: String,
    port: String,
    label: String,
    severity: String,
}

/// Both lists of one server.
pub(in crate::ops::net) struct Lists {
    expected: Vec<(String, String)>,
    admin: Vec<Admin>,
}

impl Lists {
    /// The built in lists, with the name the domain controller has here in place of `dc1`, and the files.
    pub(in crate::ops::net) fn of(host: &Host, controller: &str) -> Lists {
        let named = |place: &str| if place == "dc1" { controller } else { place }.to_string();
        let mut expected: Vec<(String, String)> = EXPECTED
            .split('|')
            .filter_map(|entry| entry.split_once(' '))
            .map(|(place, port)| (named(place), port.to_string()))
            .collect();
        let file = |name| host.net_reads().port_list(name).unwrap_or_default();
        expected.extend(complete_lines(&file("ports-expected")).filter_map(expected_line));
        let mut admin: Vec<Admin> = ADMIN
            .iter()
            .map(|(place, port, label, severity)| Admin {
                place: named(place),
                port: (*port).to_string(),
                label: (*label).to_string(),
                severity: (*severity).to_string(),
            })
            .collect();
        admin.extend(complete_lines(&file("ports-admin")).filter_map(admin_line));
        Lists { expected, admin }
    }

    pub(in crate::ops::net) fn is_expected(&self, place: &str, port: &str) -> bool {
        self.expected
            .iter()
            .any(|(wanted, spec)| (wanted == "*" || wanted == place) && in_range(port, spec))
    }

    /// The label and the severity when `place` and `port` are an admin interface.
    pub(in crate::ops::net) fn admin(&self, place: &str, port: &str) -> Option<(String, String)> {
        self.admin
            .iter()
            .find(|entry| {
                glob(&entry.place).is_some_and(|pattern| pattern.is_match(place))
                    && (entry.port == "*" || entry.port == port)
            })
            .map(|entry| (entry.label.clone(), entry.severity.clone()))
    }
}

/// `while read`: a last line without its newline is not read.
fn complete_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n'))
}

/// `name port`, with any number of blanks or tabs between them.
fn expected_line(line: &str) -> Option<(String, String)> {
    let line = line.trim_matches([' ', '\t']);
    let (place, rest) = line.split_once([' ', '\t']).unwrap_or((line, ""));
    let port = rest.trim_start_matches([' ', '\t']);
    (!place.is_empty()).then(|| (place.to_string(), port.to_string()))
}

/// `name port label [warn|info]`, split by blanks; the label may have blanks of its own.
fn admin_line(line: &str) -> Option<Admin> {
    let (place, rest) = line.split_once(' ')?;
    let (port, rest) = rest.trim_start_matches(' ').split_once(' ')?;
    let rest = rest.trim_start_matches(' ');
    let (label, severity) = match rest.rsplit_once(' ') {
        Some((label, severity @ ("warn" | "info"))) => (label.trim_end_matches(' '), severity),
        _ => (rest, "warn"),
    };
    (!place.is_empty() && !label.is_empty()).then(|| Admin {
        place: place.to_string(),
        port: port.to_string(),
        label: label.to_string(),
        severity: severity.to_string(),
    })
}

/// `in_range`: `*`, `N` or `N-M`.
fn in_range(port: &str, spec: &str) -> bool {
    if spec == "*" {
        return true;
    }
    if !spec.contains('-') {
        return port == spec;
    }
    let low = spec
        .rsplit_once('-')
        .and_then(|(low, _)| low.parse::<u32>().ok());
    let high = spec
        .split_once('-')
        .and_then(|(_, high)| high.parse::<u32>().ok());
    match (port.parse::<u32>(), low, high) {
        (Ok(port), Some(low), Some(high)) => (low..=high).contains(&port),
        _ => false,
    }
}
