//! The route files of the gateway proxy as `gateway_render.py` reads them back: only the header comments, and only files whose header
//! is valid.

use regex::Regex;

const LOCAL: &str = "# hs-gateway local v1 host=";
const PUBLIC: &str = "# hs-gateway public v1 host=";
const REFUSED_HEADERS: [&str; 4] = ["host", "content-length", "transfer-encoding", "connection"];

/// host, path, target, file.
pub(super) type Route = [String; 4];

/// One public host: its spec lines as fields, and its modes.
pub(super) struct Public {
    pub(super) host: String,
    pub(super) file: String,
    pub(super) specs: Vec<Vec<String>>,
    pub(super) mode: String,
}

pub(super) struct RouteFiles(Vec<(String, Option<String>)>);

impl RouteFiles {
    pub(super) fn new(files: Vec<(String, Option<String>)>) -> RouteFiles {
        RouteFiles(files)
    }

    /// The files `<prefix>*.yml` with their text.
    fn named<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.0.iter().filter_map(move |(name, text)| {
            let fits = name.starts_with(prefix) && name.strip_suffix(".yml").is_some();
            Some((name.as_str(), text.as_deref()?)).filter(|_| fits)
        })
    }

    pub(super) fn local_routes(&self) -> Vec<Route> {
        let rules = Rules::new();
        self.named("local-")
            .filter_map(|(file, text)| Some((file, rules.local(text)?)))
            .flat_map(|(file, (host, routes))| {
                routes
                    .into_iter()
                    .map(move |(path, target)| [host.clone(), path, target, file.to_string()])
            })
            .collect()
    }

    pub(super) fn public_hosts(&self) -> Vec<Public> {
        let rules = Rules::new();
        self.named("pub-")
            .filter_map(|(file, text)| rules.public(file, text))
            .collect()
    }

    pub(super) fn public_routes(&self) -> Vec<Route> {
        let mut routes = Vec::new();
        for public in self.public_hosts() {
            for spec in &public.specs {
                if let [kind, _service, path, target] = spec.as_slice()
                    && kind == "route"
                {
                    let fields = [&public.host, path, target, &public.file];
                    routes.push(fields.map(String::clone));
                }
            }
        }
        routes
    }

    /// The passthrough files: name and first line.
    pub(super) fn passthrough(&self) -> Vec<(&str, &str)> {
        self.0
            .iter()
            .filter(|(name, _)| name.starts_with("pt-") && name.strip_suffix(".yml").is_some())
            .map(|(name, text)| {
                let first = text.as_deref().and_then(|text| text.lines().next());
                (name.as_str(), first.unwrap_or(""))
            })
            .collect()
    }

    /// The names that hs does not manage.
    pub(super) fn unmanaged(&self) -> Vec<&str> {
        let managed = ["00-hs-", "local-", "pt-", "pub-", "."];
        self.0
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| !managed.iter().any(|start| name.starts_with(start)))
            .collect()
    }
}

/// The patterns of the header lines.
struct Rules {
    host: Option<Regex>,
    path: Option<Regex>,
    target: Option<Regex>,
    service: Option<Regex>,
    header_name: Option<Regex>,
    header_value: Option<Regex>,
}

fn matches(pattern: Option<&Regex>, text: &str) -> bool {
    pattern.is_some_and(|pattern| pattern.is_match(text))
}

impl Rules {
    fn new() -> Rules {
        let rule = |pattern| Regex::new(pattern).ok();
        Rules {
            host: rule(r"^[a-z0-9]([a-z0-9.-]{0,251}[a-z0-9])?$"),
            path: rule(r"^/[A-Za-z0-9._/-]{0,100}$"),
            target: rule(r"^(https://)?[0-9a-fA-F.:\[\]]+:[0-9]{1,5}$"),
            service: rule(r"^[a-z0-9][a-z0-9-]{0,40}$"),
            header_name: rule(r"^[A-Za-z0-9-]{1,64}$"),
            header_value: rule(r"^[\x20-\x7e]{1,200}$"),
        }
    }

    /// `read_file`: the host and the `# route path= target=` lines below it.
    fn local(&self, text: &str) -> Option<(String, Vec<(String, String)>)> {
        let mut lines = text.split('\n');
        let host = lines.next()?.strip_prefix(LOCAL)?.trim();
        if !matches(self.host.as_ref(), host) {
            return None;
        }
        let mut routes = Vec::new();
        for line in lines {
            let words: Vec<&str> = line.split(' ').collect();
            let ["#", "route", path, target] = words.as_slice() else {
                break;
            };
            let (Some(path), Some(target)) =
                (path.strip_prefix("path="), target.strip_prefix("target="))
            else {
                break;
            };
            if !matches(self.path.as_ref(), path) || !matches(self.target.as_ref(), target) {
                return None;
            }
            routes.push((path.to_string(), target.to_string()));
        }
        Some((host.to_string(), routes))
    }

    /// `read_pub`: the host, the modes and at least one valid `# spec` line.
    fn public(&self, file: &str, text: &str) -> Option<Public> {
        let mut lines = text.split('\n');
        let head = lines.next()?.strip_prefix(PUBLIC)?.trim();
        let (host, mode) = head.split_once(" mode=").unwrap_or((head, ""));
        let mode = if mode.is_empty() { "tunnel" } else { mode };
        let parts: Vec<&str> = mode.split(',').collect();
        // each mode once, in this order; http only beside direct
        let ordered: Vec<&str> = ["tunnel", "direct", "http"]
            .into_iter()
            .filter(|known| parts.contains(known))
            .collect();
        let unpaired = parts.contains(&"http") && !parts.contains(&"direct");
        if !matches(self.host.as_ref(), host) || parts != ordered || unpaired {
            return None;
        }
        let mut specs = Vec::new();
        for line in lines {
            let Some(rest) = line.strip_prefix("# spec ") else {
                break;
            };
            specs.push(self.spec(rest)?);
        }
        (!specs.is_empty()).then(|| Public {
            host: host.to_string(),
            file: file.to_string(),
            specs,
            mode: mode.to_string(),
        })
    }

    /// `pub_line_ok` on the fields of one spec line; the last field keeps its blanks.
    fn spec(&self, rest: &str) -> Option<Vec<String>> {
        let kind = rest.split(' ').next()?;
        let count = match kind {
            "route" | "reqh" | "resh" => 3,
            "auth" | "skip" => 2,
            _ => return None,
        };
        let fields: Vec<&str> = rest.splitn(count + 1, ' ').collect();
        let [_, service, value, more @ ..] = fields.as_slice() else {
            return None;
        };
        let plain_target =
            |text: &str| matches(self.target.as_ref(), text) && !text.starts_with("https://");
        let is_valid = match (kind, more) {
            ("route", [target]) => matches(self.path.as_ref(), value) && plain_target(target),
            ("auth", []) => plain_target(value),
            ("skip", []) => matches(self.path.as_ref(), value),
            ("reqh" | "resh", [header]) => {
                matches(self.header_name.as_ref(), value)
                    && !REFUSED_HEADERS.contains(&value.to_ascii_lowercase().as_str())
                    && matches(self.header_value.as_ref(), header)
            }
            _ => false,
        };
        let is_valid = is_valid && matches(self.service.as_ref(), service);
        is_valid.then(|| fields.iter().map(|field| (*field).to_string()).collect())
    }
}
