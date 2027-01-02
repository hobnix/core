//! A gateway proxy from memory.

use crate::system::Gateway;
use std::collections::BTreeMap;

/// What a test says the server has.
#[derive(Debug, Default)]
pub struct FakeGateway {
    /// The route folder: name and text.
    pub route_files: Vec<(String, Option<String>)>,
    /// The text of `gateway-public`.
    pub public_file: String,
    /// The setting `reverseProxy`.
    pub reverse_proxy: Option<String>,
    /// What systemd says.
    pub unit_state: String,
    /// The listening line of a port.
    pub listeners: BTreeMap<String, String>,
    /// The answer for a name.
    pub names: BTreeMap<String, String>,
    /// The address of the server.
    pub host_ip: String,
    /// Issuer and end date by host.
    pub certificates: BTreeMap<String, String>,
    /// The status code by URL.
    pub codes: BTreeMap<String, String>,
    /// The journal.
    pub journal: String,
    /// The time.
    pub now: i64,
}

impl Gateway for FakeGateway {
    fn route_files(&self) -> Vec<(String, Option<String>)> {
        self.route_files.clone()
    }

    fn public_file(&self) -> String {
        self.public_file.clone()
    }

    fn reverse_proxy(&self) -> Option<String> {
        self.reverse_proxy.clone()
    }

    fn unit_state(&self) -> String {
        self.unit_state.clone()
    }

    fn listener(&self, port: &str) -> String {
        self.listeners.get(port).cloned().unwrap_or_default()
    }

    fn resolve(&self, name: &str) -> String {
        // a name under a wildcard is asked with a random label: the test names the domain
        let below = name.split_once('.').map_or("", |(_, domain)| domain);
        let found = self.names.get(name).or_else(|| self.names.get(below));
        found.cloned().unwrap_or_default()
    }

    fn host_ip(&self) -> String {
        self.host_ip.clone()
    }

    fn certificate(&self, _port: &str, host: &str) -> String {
        self.certificates.get(host).cloned().unwrap_or_default()
    }

    fn http_code(&self, url: &str) -> String {
        self.codes.get(url).cloned().unwrap_or_default()
    }

    fn journal(&self) -> String {
        self.journal.clone()
    }

    fn now(&self) -> i64 {
        self.now
    }
}
