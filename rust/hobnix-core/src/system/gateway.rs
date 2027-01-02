//! What the reads of the gateway proxy ask this server (scripts/gateway.sh): the route files, the public ports, the state of Traefik, who
//! holds a port, one name lookup, the certificate and the answer a host gives. Every method only reads.

use super::SystemName;
use super::config::{CommandLine, Config};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use crate::Secret;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `ip`, `ss`, `getent` and `systemctl` answer at once; a hung one is stopped.
const QUICK: Duration = Duration::from_secs(10);
/// `timeout 5 openssl s_client`.
const HANDSHAKE: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 4 << 20;

/// The gateway proxy as its reads see it. Where a program cannot be run, the text is empty, as the script takes it.
pub trait Gateway: fmt::Debug + Send + Sync {
    /// Read. The names in the route folder with their text (None: cannot be read), sorted by name.
    fn route_files(&self) -> Vec<(String, Option<String>)>;

    /// Read. The text of `gateway-public` (the public ports and the ACME mode).
    fn public_file(&self) -> String;

    /// Read. The runtime setting `reverseProxy`.
    fn reverse_proxy(&self) -> Option<String>;

    /// Read. What `systemctl is-active traefik` says.
    fn unit_state(&self) -> String;

    /// Read. The first line of `ss -Hltnp` for a listening TCP port.
    fn listener(&self, port: &str) -> String;

    /// Read. What `getent ahostsv4` prints for a name.
    fn resolve(&self, name: &str) -> String;

    /// Read. The address of this server (`br0`).
    fn host_ip(&self) -> String;

    /// Read. Issuer and end of the certificate served for `host` on the local port (`openssl x509 -issuer -enddate`).
    fn certificate(&self, port: &str, host: &str) -> String;

    /// Read. The status code of a GET without redirects.
    fn http_code(&self, url: &str) -> String;

    /// Read. The journal of Traefik of the last two days.
    fn journal(&self) -> String;

    /// Read. Seconds since 1970.
    fn now(&self) -> i64;
}

/// The [`Gateway`] of this machine. The `*_instead` fields are the test knobs of the script.
#[derive(Debug)]
pub(crate) struct GatewayTools {
    routes: PathBuf,
    public: PathBuf,
    setting: PathBuf,
    unit_instead: Option<PathBuf>,
    listeners_instead: Option<PathBuf>,
    resolve_instead: Option<CommandLine>,
    address_instead: Option<String>,
    curl_instead: Option<CommandLine>,
    journal_instead: Option<PathBuf>,
    systemctl: Option<Program>,
    ss: Option<Program>,
    getent: Option<Program>,
    ip: Option<Program>,
    openssl: Option<Program>,
    curl: Option<Program>,
    journalctl: Option<Program>,
    search_path: OsString,
}

impl GatewayTools {
    pub(crate) fn new(config: &Config) -> GatewayTools {
        let path = |name| config.filled(name).map(PathBuf::from);
        let routes = path("HS_GATEWAY_DIR").unwrap_or_else(|| PathBuf::from("/var/lib/hs-gateway"));
        GatewayTools {
            routes: routes.join("routes"),
            public: config.etc_folder().join("gateway-public"),
            setting: config.settings_folder().join("reverseProxy"),
            unit_instead: path("HS_GATEWAY_UNIT_STATE"),
            listeners_instead: path("HS_GATEWAY_LISTENERS"),
            resolve_instead: config
                .filled("HS_GATEWAY_RESOLVE")
                .and_then(|_| config.command_line("HS_GATEWAY_RESOLVE", "getent")),
            address_instead: config.filled("HS_HOST_IP").map(str::to_string),
            curl_instead: config
                .filled("HS_GATEWAY_CURL")
                .and_then(|_| config.command_line("HS_GATEWAY_CURL", "curl")),
            journal_instead: path("HS_GATEWAY_JOURNAL"),
            systemctl: config.program("systemctl"),
            ss: config.program("ss"),
            getent: config.program("getent"),
            ip: config.program("ip"),
            openssl: config.program("openssl"),
            curl: config.program("curl"),
            journalctl: config.program("journalctl"),
            search_path: config.search_path().to_os_string(),
        }
    }

    fn output(
        &self,
        program: Option<&Program>,
        args: &[&str],
        input: Option<&Secret>,
        limit: Duration,
    ) -> String {
        let Some(program) = program else {
            return String::new();
        };
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: input.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Gateway, "run", "a gateway tool");
        finished
            .map(|done| String::from_utf8_lossy(&done.stdout).into_owned())
            .unwrap_or_default()
    }

    /// The knob's command with one more word.
    fn instead(&self, line: &CommandLine, word: &str) -> String {
        let mut args: Vec<&str> = line.arguments.iter().map(String::as_str).collect();
        args.push(word);
        self.output(Some(&line.program), &args, None, QUICK)
    }
}

fn text_of(path: &PathBuf) -> String {
    fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

impl Gateway for GatewayTools {
    fn route_files(&self) -> Vec<(String, Option<String>)> {
        let Ok(entries) = fs::read_dir(&self.routes) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let text = fs::read_to_string(self.routes.join(&name)).ok();
                (name, text)
            })
            .collect()
    }

    fn public_file(&self) -> String {
        text_of(&self.public)
    }

    fn reverse_proxy(&self) -> Option<String> {
        let text = fs::read_to_string(&self.setting).ok()?;
        Some(text.lines().next().unwrap_or_default().to_string())
    }

    fn unit_state(&self) -> String {
        match &self.unit_instead {
            Some(file) => text_of(file),
            None => self.output(
                self.systemctl.as_ref(),
                &["is-active", "traefik"],
                None,
                QUICK,
            ),
        }
    }

    fn listener(&self, port: &str) -> String {
        if let Some(file) = &self.listeners_instead {
            let end = format!(":{port}");
            let holds = |line: &&str| {
                let local = line.split_whitespace().nth(3);
                local.is_some_and(|local| local.ends_with(&end))
            };
            return text_of(file).lines().find(holds).unwrap_or("").to_string();
        }
        let filter = format!("sport = :{port}");
        let printed = self.output(self.ss.as_ref(), &["-Hltnp", &filter], None, QUICK);
        printed.lines().next().unwrap_or("").to_string()
    }

    fn resolve(&self, name: &str) -> String {
        match &self.resolve_instead {
            Some(line) => self.instead(line, name),
            None => self.output(self.getent.as_ref(), &["ahostsv4", name], None, QUICK),
        }
    }

    fn host_ip(&self) -> String {
        if let Some(address) = &self.address_instead {
            return address.clone();
        }
        let args = ["-4", "-o", "addr", "show", "br0"];
        let printed = self.output(self.ip.as_ref(), &args, None, QUICK);
        let address = printed
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(3));
        address
            .and_then(|address| address.split('/').next())
            .unwrap_or("")
            .to_string()
    }

    fn certificate(&self, port: &str, host: &str) -> String {
        let to = format!("127.0.0.1:{port}");
        let args = ["s_client", "-connect", &to, "-servername", host];
        let served = Secret::new(self.output(self.openssl.as_ref(), &args, None, HANDSHAKE));
        let read = ["x509", "-noout", "-issuer", "-enddate"];
        self.output(self.openssl.as_ref(), &read, Some(&served), QUICK)
    }

    fn http_code(&self, url: &str) -> String {
        if let Some(line) = &self.curl_instead {
            return self.instead(line, url);
        }
        let args = [
            "-s",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "--max-time",
            "6",
            "--",
            url,
        ];
        self.output(self.curl.as_ref(), &args, None, QUICK)
    }

    fn journal(&self) -> String {
        if let Some(file) = &self.journal_instead {
            return text_of(file);
        }
        let args = ["-u", "traefik", "--since", "-2d", "-o", "cat", "--no-pager"];
        self.output(self.journalctl.as_ref(), &args, None, QUICK)
    }

    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_secs()).ok())
            .unwrap_or(0)
    }
}
