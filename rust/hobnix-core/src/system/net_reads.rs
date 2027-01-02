//! What the reads of the network ask this server (`lib/nic.sh`, `lib/netcheck.sh`, `netmap-counters.sh`): the cards and counters under
//! `/sys/class/net`, what `ip` says about the default route and the addresses, one name lookup, and the counters Incus keeps per instance.

use super::config::{CommandLine, Config};
use super::incus_query::IncusQuery;
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use super::{SystemError, SystemName};
use serde_json::Value;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// `ip` and `getent` answer at once; a hung one is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(10);
const OUTPUT_LIMIT: usize = 1 << 20;
/// The time of a check when nothing else is given.
const DEFAULT_CHECK_HOST: &str = "github.com";

/// The network of this server as its reads see it. Every method only reads.
pub trait NetReads: fmt::Debug + Send + Sync {
    /// Read. The physical cards of the folder the network check reads (`HS_SYS_NET`), sorted by name.
    fn cards(&self) -> Vec<String>;

    /// Read. The MAC address of a card; None when it cannot be read.
    fn mac(&self, card: &str) -> Option<String>;

    /// Read. Whether the card is a wireless one.
    fn is_wireless(&self, card: &str) -> bool;

    /// Read. What `ip -o route show default` prints; empty when it cannot be run.
    fn default_route(&self) -> String;

    /// Read. What `ip -o -4 addr show [dev <device>] scope global` prints; empty when it cannot be run.
    fn global_addresses(&self, device: Option<&str>) -> String;

    /// Read. The address `getent hosts` gives for the name; None when it does not resolve.
    fn resolve(&self, name: &str) -> Option<String>;

    /// Read. The name the check resolves (`HS_NETCHECK_HOST`).
    fn check_host(&self) -> String;

    /// Read. The time of the check in seconds since 1970 (`HS_NETCHECK_NOW`, else now); None when the given text is no number.
    fn check_time(&self) -> Option<i64>;

    /// Read. What `ip route show default` prints for the counters (`HS_IP`); empty when it cannot be run.
    fn counter_route(&self) -> String;

    /// Read. The text of the byte counters `rx` and `tx` of an interface in the folder of the counters (`HS_NET_DIR`).
    fn byte_counters(&self, interface: &str) -> Option<(String, String)>;

    /// Read. The first port of a bridge that is a physical card; None when the interface is no bridge or has none.
    fn physical_port(&self, bridge: &str) -> Option<String>;

    /// Read. The state of an interface in the folder of the counters (`operstate`); None when it cannot be read or is empty.
    fn oper_state(&self, interface: &str) -> Option<String>;

    /// Read. The name of this server as the map shows it (`HS_HOSTNAME`, else the host name); empty when it cannot be read.
    fn server_name(&self) -> String;

    /// Read. The interfaces of the folder of the counters whose name starts with `br`, sorted.
    fn bridges(&self) -> Vec<String>;

    /// Read. What `ss` prints for the sockets that listen on this server (`HS_SS -H -tulnp`); empty when it cannot be run.
    fn host_sockets(&self) -> String;

    /// Read. The IPv4 addresses of this server: `HS_HOST_ADDRS`, else those `ip -4 -o addr show` lists.
    fn host_addresses(&self) -> Vec<String>;

    /// Read. The text of a list in the state folder (`ports-expected`, `ports-admin`); None when it cannot be read.
    fn port_list(&self, name: &str) -> Option<String>;

    /// Read. The name of the instance of the reverse proxy (`HS_ZORAXY`, else `zoraxy`).
    fn proxy_instance(&self) -> String;

    /// Read. Every instance with its state, as `incus query /1.0/instances?recursion=2` answers.
    ///
    /// # Errors
    /// As the query; `Unparsable` when the answer is no list.
    fn instance_states(&self) -> Result<Vec<Value>, SystemError>;
}

/// The [`NetReads`] of this machine.
#[derive(Debug)]
pub(crate) struct NetReadTools {
    cards: PathBuf,
    counters: PathBuf,
    ip: Option<Program>,
    counter_ip: Option<CommandLine>,
    getent: Option<Program>,
    incus: IncusQuery,
    search_path: OsString,
    check_host: String,
    check_time: Option<String>,
    sockets: Option<CommandLine>,
    addresses: Option<String>,
    state_folder: PathBuf,
    proxy: String,
    server_name: Option<String>,
}

impl NetReadTools {
    pub(crate) fn new(config: &Config) -> NetReadTools {
        let folder = |name| PathBuf::from(config.filled(name).unwrap_or("/sys/class/net"));
        NetReadTools {
            cards: folder("HS_SYS_NET"),
            counters: folder("HS_NET_DIR"),
            ip: config.program("ip"),
            counter_ip: config.command_line("HS_IP", "ip"),
            getent: config.program("getent"),
            incus: IncusQuery::new(config),
            search_path: config.search_path().to_os_string(),
            check_host: config
                .filled("HS_NETCHECK_HOST")
                .unwrap_or(DEFAULT_CHECK_HOST)
                .to_string(),
            check_time: config.filled("HS_NETCHECK_NOW").map(str::to_string),
            sockets: config.command_line("HS_SS", "ss"),
            addresses: config.filled("HS_HOST_ADDRS").map(str::to_string),
            state_folder: config.state_folder(),
            proxy: config.filled("HS_ZORAXY").unwrap_or("zoraxy").to_string(),
            server_name: config.filled("HS_HOSTNAME").map(str::to_string),
        }
    }

    /// The output of one program; a failure is no output, as `|| true` of the scripts.
    fn output(&self, program: &Program, args: &[&str]) -> String {
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        process::run(&call, SystemName::NetCards, "run", "a network tool")
            .map(|finished| String::from_utf8_lossy(&finished.stdout).into_owned())
            .unwrap_or_default()
    }

    fn ip(&self, args: &[&str]) -> String {
        self.ip
            .as_ref()
            .map_or_else(String::new, |program| self.output(program, args))
    }
}

/// The names in a folder that a shell glob `*` would list, sorted.
fn names(folder: &PathBuf) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

impl NetReads for NetReadTools {
    fn cards(&self) -> Vec<String> {
        names(&self.cards)
            .into_iter()
            .filter(|name| {
                let path = self.cards.join(name);
                path.is_dir() && path.join("device").exists()
            })
            .collect()
    }

    fn mac(&self, card: &str) -> Option<String> {
        let text = fs::read_to_string(self.cards.join(card).join("address")).ok()?;
        Some(text.trim_end_matches('\n').to_string())
    }

    fn is_wireless(&self, card: &str) -> bool {
        let path = self.cards.join(card);
        path.join("wireless").exists() || path.join("phy80211").exists()
    }

    fn default_route(&self) -> String {
        self.ip(&["-o", "route", "show", "default"])
    }

    fn global_addresses(&self, device: Option<&str>) -> String {
        match device {
            Some(device) => {
                self.ip(&["-o", "-4", "addr", "show", "dev", device, "scope", "global"])
            }
            None => self.ip(&["-o", "-4", "addr", "show", "scope", "global"]),
        }
    }

    fn resolve(&self, name: &str) -> Option<String> {
        let text = self.output(self.getent.as_ref()?, &["hosts", name]);
        text.lines()
            .next()
            .and_then(|line| line.split_whitespace().next())
            .map(str::to_string)
    }

    fn check_host(&self) -> String {
        self.check_host.clone()
    }

    fn check_time(&self) -> Option<i64> {
        match &self.check_time {
            Some(text) => text.parse().ok(),
            None => Some(crate::jobs::now_whole_seconds()),
        }
    }

    fn counter_route(&self) -> String {
        let Some(line) = &self.counter_ip else {
            return String::new();
        };
        let mut args: Vec<&str> = line.arguments.iter().map(String::as_str).collect();
        args.extend(["route", "show", "default"]);
        self.output(&line.program, &args)
    }

    fn byte_counters(&self, interface: &str) -> Option<(String, String)> {
        if interface.is_empty() || interface.contains('/') {
            return None;
        }
        let folder = self.counters.join(interface).join("statistics");
        let read = |name| {
            let text = fs::read_to_string(folder.join(name)).ok()?;
            Some(text.trim_end_matches('\n').to_string())
        };
        Some((read("rx_bytes")?, read("tx_bytes")?))
    }

    fn physical_port(&self, bridge: &str) -> Option<String> {
        if bridge.is_empty() || bridge.contains('/') {
            return None;
        }
        names(&self.counters.join(bridge).join("brif"))
            .into_iter()
            .find(|port| self.counters.join(port).join("device").exists())
    }

    fn bridges(&self) -> Vec<String> {
        names(&self.counters)
            .into_iter()
            .filter(|name| name.starts_with("br") && self.counters.join(name).exists())
            .collect()
    }

    fn oper_state(&self, interface: &str) -> Option<String> {
        if interface.is_empty() {
            return None;
        }
        let state = fs::read_to_string(self.counters.join(interface).join("operstate")).ok()?;
        let state = state.trim_end_matches('\n');
        (!state.is_empty()).then(|| state.to_string())
    }

    fn server_name(&self) -> String {
        self.server_name
            .clone()
            .or_else(super::host_name)
            .unwrap_or_default()
    }

    fn host_sockets(&self) -> String {
        let Some(line) = &self.sockets else {
            return String::new();
        };
        let mut args: Vec<&str> = line.arguments.iter().map(String::as_str).collect();
        args.extend(["-H", "-tulnp"]);
        self.output(&line.program, &args)
    }

    fn host_addresses(&self) -> Vec<String> {
        match &self.addresses {
            Some(given) => given.split_whitespace().map(str::to_string).collect(),
            None => self
                .ip(&["-4", "-o", "addr", "show"])
                .lines()
                .filter_map(|line| line.split_whitespace().nth(3))
                .map(|address| address.split('/').next().unwrap_or(address).to_string())
                .collect(),
        }
    }

    fn port_list(&self, name: &str) -> Option<String> {
        let bytes = fs::read(self.state_folder.join(name)).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn proxy_instance(&self) -> String {
        self.proxy.clone()
    }

    fn instance_states(&self) -> Result<Vec<Value>, SystemError> {
        let path = "/1.0/instances?recursion=2";
        let bytes = self.incus.run(path)?;
        serde_json::from_slice::<Vec<Value>>(&bytes).map_err(|_unreadable| {
            SystemError::new(
                SystemName::Incus,
                "query",
                path,
                super::SystemErrorKind::Unparsable,
            )
        })
    }
}
