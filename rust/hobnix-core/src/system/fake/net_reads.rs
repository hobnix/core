//! A fake of the network reads: what a test puts in is what it gets.

use crate::system::{NetReads, SystemError};
use serde_json::Value;
use std::collections::BTreeMap;

/// The fake [`NetReads`].
#[derive(Debug, Clone, Default)]
pub struct FakeNetReads {
    /// The physical cards, sorted.
    pub cards: Vec<String>,
    /// The MAC address of a card.
    pub macs: BTreeMap<String, String>,
    /// The wireless cards.
    pub wireless: Vec<String>,
    /// The default route, for the check and for the counters.
    pub route: String,
    /// The global addresses.
    pub addresses: String,
    /// What a name resolves to.
    pub resolved: Option<String>,
    /// The time of the check.
    pub time: Option<i64>,
    /// The byte counters of an interface.
    pub counters: BTreeMap<String, (String, String)>,
    /// The physical port of a bridge.
    pub ports: BTreeMap<String, String>,
    /// The bridges.
    pub bridges: Vec<String>,
    /// The instances with their state.
    pub instances: Vec<Value>,
    /// What `ss` prints on this server.
    pub sockets: String,
    /// The addresses of this server.
    pub host_addresses: Vec<String>,
    /// The state of each interface.
    pub oper_states: BTreeMap<String, String>,
    /// The name of the server.
    pub server_name: String,
    /// The lists of the state folder by name.
    pub port_lists: BTreeMap<String, String>,
}

impl NetReads for FakeNetReads {
    fn cards(&self) -> Vec<String> {
        self.cards.clone()
    }

    fn mac(&self, card: &str) -> Option<String> {
        self.macs.get(card).cloned()
    }

    fn is_wireless(&self, card: &str) -> bool {
        self.wireless.iter().any(|name| name == card)
    }

    fn default_route(&self) -> String {
        self.route.clone()
    }

    fn global_addresses(&self, _device: Option<&str>) -> String {
        self.addresses.clone()
    }

    fn resolve(&self, _name: &str) -> Option<String> {
        self.resolved.clone()
    }

    fn check_host(&self) -> String {
        "example.org".to_string()
    }

    fn check_time(&self) -> Option<i64> {
        self.time
    }

    fn counter_route(&self) -> String {
        self.route.clone()
    }

    fn byte_counters(&self, interface: &str) -> Option<(String, String)> {
        self.counters.get(interface).cloned()
    }

    fn physical_port(&self, bridge: &str) -> Option<String> {
        self.ports.get(bridge).cloned()
    }

    fn bridges(&self) -> Vec<String> {
        self.bridges.clone()
    }

    fn oper_state(&self, interface: &str) -> Option<String> {
        self.oper_states.get(interface).cloned()
    }

    fn server_name(&self) -> String {
        self.server_name.clone()
    }

    fn host_sockets(&self) -> String {
        self.sockets.clone()
    }

    fn host_addresses(&self) -> Vec<String> {
        self.host_addresses.clone()
    }

    fn port_list(&self, name: &str) -> Option<String> {
        self.port_lists.get(name).cloned()
    }

    fn proxy_instance(&self) -> String {
        "zoraxy".to_string()
    }

    fn instance_states(&self) -> Result<Vec<Value>, SystemError> {
        Ok(self.instances.clone())
    }
}
