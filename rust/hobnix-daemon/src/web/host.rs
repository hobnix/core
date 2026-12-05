//! The Host check against DNS rebinding (ADR 0037 rule 15): a port of `board_host_ok` of scripts/web-serve.py, line for line. A page on
//! an attacker's name that resolves to this server would be same-origin with it, so every request must name this server.

use super::config::StartValues;
use super::text::{python_lower, python_strip};
use hobnix_core::system;
use std::net::{IpAddr, Ipv6Addr};

/// The names this server answers to, from the start values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HostNames {
    /// The machine's name and the setting `hostName`, lower case.
    names: Vec<String>,
    /// The setting `webAllowedHosts`, lower case and without spaces.
    allowed: String,
    /// `<site>.<realm>` of the gateway, or empty.
    local_domain: String,
}

impl HostNames {
    /// The names of `values`, as `board_host_ok` gathers them for each request. Without `machine_name` (no start file) the kernel's
    /// host name stands in, as `socket.gethostname()` there. An empty name is left out: it would let `Host: .` in.
    pub(crate) fn new(values: &StartValues) -> HostNames {
        let machine = if values.machine_name.is_empty() {
            system::host_name().unwrap_or_default()
        } else {
            values.machine_name.clone()
        };
        let names = [machine.as_str(), values.host_name.as_str()]
            .into_iter()
            .filter(|name| !name.is_empty())
            .map(python_lower)
            .collect();
        HostNames {
            names,
            allowed: python_lower(&values.allowed_hosts).replace(' ', ""),
            local_domain: values.local_domain.clone(),
        }
    }

    /// True when `host_header` (the first `Host` header, empty when there is none) names this server. `is_secure` is `HS_WEB_SECURE`:
    /// behind `tailscale serve` any `*.ts.net` name is ours.
    pub(crate) fn is_ours(&self, host_header: &str, is_secure: bool) -> bool {
        let lowered = python_lower(python_strip(host_header));
        let mut host = lowered.as_str();
        if let Some(bracketed) = host.strip_prefix('[') {
            host = bracketed.split(']').next().unwrap_or_default();
        } else if host.matches(':').count() == 1 {
            host = host.split(':').next().unwrap_or_default();
        }
        if host.is_empty() {
            return false;
        }
        if is_ip_literal(host) {
            return true;
        }
        let host = host.trim_end_matches('.');
        let names = &self.names;
        if names
            .iter()
            .any(|name| host == name || host.strip_suffix(".local") == Some(name))
        {
            return true;
        }
        if host.ends_with(".ts.net") {
            let first = host.split('.').next().unwrap_or_default();
            if is_secure || names.iter().any(|name| name == first) {
                // Tailscale owns that DNS, and the machine's name there can differ from hostName
                return true;
            }
        }
        let is_allowed = self.allowed == "*"
            || self
                .allowed
                .split(',')
                .filter(|name| !name.is_empty())
                .any(|name| name.trim_end_matches('.') == host);
        if is_allowed {
            return true;
        }
        let domain = self.local_domain.as_str();
        !domain.is_empty()
            && (host == domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|rest| rest.ends_with('.')))
    }
}

/// True for what Python's `ipaddress.ip_address` takes: an IPv4 or IPv6 address, the latter also with a scope (`fe80::1%eth0`: one `%`
/// and a scope that is not empty).
fn is_ip_literal(host: &str) -> bool {
    match host.split_once('%') {
        None => host.parse::<IpAddr>().is_ok(),
        Some((address, scope)) => {
            !scope.is_empty() && !scope.contains('%') && address.parse::<Ipv6Addr>().is_ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ipv6_address_with_a_scope_is_an_ip_literal() {
        assert!(is_ip_literal("fe80::1%eth0"));
        assert!(!is_ip_literal("fe80::1%"));
        assert!(!is_ip_literal("fe80::1%a%b"));
        assert!(!is_ip_literal("1.2.3.4%eth0"));
        assert!(!is_ip_literal("01.2.3.4"));
    }

    fn names(host_name: &str, allowed: &str, domain: &str) -> HostNames {
        HostNames::new(&StartValues {
            host_name: host_name.to_string(),
            machine_name: "nixos".to_string(),
            allowed_hosts: allowed.to_string(),
            local_domain: domain.to_string(),
            rust_routes: Vec::new(),
        })
    }

    // tests/web-login-test.py, class HostAllowlist
    #[test]
    fn own_names_pass() {
        let ours = names("homebox", "", "");
        for host in [
            "127.0.0.1:8080",
            "192.168.1.5",
            "[::1]:8080",
            "homebox",
            "homebox:8080",
            "homebox.local",
            "HOMEBOX.LOCAL.",
            "nixos",
        ] {
            assert!(ours.is_ours(host, false), "{host}");
        }
    }

    #[test]
    fn a_foreign_or_empty_name_is_refused() {
        let ours = names("homebox", "", "");
        for host in ["evil.example.com", "", "  ", "[]", "homebox.evil", "a:b:c"] {
            assert!(!ours.is_ours(host, false), "{host:?}");
        }
    }

    #[test]
    fn a_tailnet_name_needs_our_machine_name_without_tailscale_serve() {
        let ours = names("homebox", "", "");
        assert!(ours.is_ours("homebox.tail1234.ts.net", false));
        assert!(!ours.is_ours("other.tail1234.ts.net", false));
        assert!(ours.is_ours("other.tail1234.ts.net", true));
    }

    #[test]
    fn the_setting_lets_a_name_in_and_star_switches_off() {
        assert!(!names("homebox", "", "").is_ours("nas.example.org", false));
        let listed = names("homebox", "nas.example.org, files.lan", "");
        assert!(listed.is_ours("nas.example.org", false));
        assert!(listed.is_ours("FILES.lan:8080", false));
        assert!(!listed.is_ours("evil.example.com", false));
        assert!(names("homebox", "*", "").is_ours("evil.example.com", false));
        assert!(!names("homebox", "*,a", "").is_ours("evil.example.com", false));
    }

    #[test]
    fn without_names_in_the_start_file_the_kernel_host_name_stands_in() {
        let ours = HostNames::new(&StartValues::default());
        for host in [".", ".local", ".ts.net", "..", ""] {
            assert!(!ours.is_ours(host, false), "{host:?}");
        }
        let kernel = system::host_name().expect("a host name");
        assert!(ours.is_ours(&format!("{kernel}.local"), false));
        assert!(ours.is_ours(&kernel, false));
    }

    // tests/web-board-test.py, test_host_header
    #[test]
    fn the_local_domain_and_names_below_it_pass() {
        let ours = names("homeserver", "", "main.home.lan");
        for host in [
            "192.168.1.9:8480",
            "[fd7a::1]:8480",
            "homeserver",
            "homeserver:8480",
            "homeserver.local",
            "main.home.lan",
            "jellyfin.main.home.lan",
            "homeserver.tail1234.ts.net",
        ] {
            assert!(ours.is_ours(host, false), "{host}");
        }
        for host in [
            "evil.example",
            "evil.example:8480",
            "homeserver.evil.example",
            "other.tail1234.ts.net",
            "main.home.lan.evil.com",
            "xmain.home.lan",
        ] {
            assert!(!ours.is_ours(host, false), "{host}");
        }
    }
}
