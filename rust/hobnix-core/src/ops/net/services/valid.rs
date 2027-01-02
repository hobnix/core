//! Whether a service description may be used: the rules of `problems` and `stat_problems` of scripts/services.py, without their messages
//! (`services check` and every change stay in the script). Where Python would take a value of the wrong kind, this refuses it.

use super::descriptor::Descriptor;
use regex::Regex;
use toml::{Table, Value};

const EXPOSURES: [&str; 3] = ["never-public", "private-ok", "public-ok"];
const WANTS: [&str; 6] = [
    "reverse-proxy",
    "local-proxy",
    "dns",
    "dashboard",
    "monitoring",
    "private-access",
];
const CLEARABLE: [&str; 2] = ["auth", "public_paths"];
const REFUSED_HEADERS: [&str; 4] = ["host", "content-length", "transfer-encoding", "connection"];
const MAX_HEADERS: usize = 8;
const MAX_STATS: usize = 3;
const STAT_KEYS: [&str; 10] = [
    "kind", "label", "path", "pointer", "reduce", "where", "secret", "auth", "unit", "format",
];
const STAT_AUTHS: [&str; 3] = ["mediabrowser", "x-api-key", "bearer"];
const STAT_FORMATS: [&str; 3] = ["int", "float1", "text"];

/// The patterns of the values.
pub(super) struct Rules {
    name: Option<Regex>,
    label: Option<Regex>,
    fqdn: Option<Regex>,
    host: Option<Regex>,
    path: Option<Regex>,
    header_name: Option<Regex>,
    header_value: Option<Regex>,
    stat_path: Option<Regex>,
    secret: Option<Regex>,
    pointer: Option<Regex>,
}

/// A pattern that does not build refuses everything.
fn matches(pattern: Option<&Regex>, text: &str) -> bool {
    pattern.is_some_and(|pattern| pattern.is_match(text))
}

/// Every entry of a list is a text that passes; no list is no entry.
fn each(value: Option<&Value>, passes: impl Fn(&str) -> bool) -> bool {
    value.is_none_or(|value| {
        value
            .as_array()
            .is_some_and(|list| list.iter().all(|entry| entry.as_str().is_some_and(&passes)))
    })
}

fn is_short(value: Option<&Value>, most: usize) -> bool {
    value.is_none_or(|value| {
        value
            .as_str()
            .is_some_and(|text| text.chars().count() <= most)
    })
}

fn one_of(value: Option<&Value>, known: &[&str]) -> bool {
    value.is_none_or(|value| value.as_str().is_some_and(|text| known.contains(&text)))
}

impl Rules {
    pub(super) fn new() -> Rules {
        let rule = |pattern| Regex::new(pattern).ok();
        Rules {
            name: rule(r"^[a-z0-9][a-z0-9-]{0,40}$"),
            label: rule(r"^[a-z0-9]([a-z0-9-]*[a-z0-9])?$"),
            fqdn: rule(r"^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}$"),
            host: rule(r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,100}$"),
            path: rule(r"^/[A-Za-z0-9._/-]*$"),
            header_name: rule(r"^[A-Za-z0-9-]{1,64}$"),
            header_value: rule(r"^[\x20-\x7e]{1,200}$"),
            stat_path: rule(r"^/[A-Za-z0-9._~/?&=%,-]{0,200}$"),
            secret: rule(r"^stat-[a-z0-9][a-z0-9-]{0,40}$"),
            pointer: rule(r"^(/[^/]*)*$"),
        }
    }

    pub(super) fn is_valid(&self, file: &str, service: &Descriptor) -> bool {
        self.has_a_target(file, service)
            && Rules::may_be_exposed(service)
            && self.has_good_names(file, service)
            && self.has_good_paths(service)
            && self.has_good_extras(service)
            && self.has_good_stats(service)
    }

    /// Its name, one machine, a port and a scheme.
    fn has_a_target(&self, file: &str, service: &Descriptor) -> bool {
        let named = service.value("name").and_then(Value::as_str) == Some(file)
            && matches(self.name.as_ref(), file);
        let container = service.filled("container").is_some();
        let host = service.filled("host");
        let good_host = host
            .as_ref()
            .is_none_or(|host| matches(self.host.as_ref(), host));
        let port = service.value("port").and_then(Value::as_integer);
        named
            && container != host.is_some()
            && good_host
            && port.is_some_and(|port| (1..=65535).contains(&port))
            && one_of(service.value("scheme"), &["http", "https"])
    }

    /// A known exposure, and an admin page is public only through its public paths.
    fn may_be_exposed(service: &Descriptor) -> bool {
        let whole = service.filled("public_paths").is_none();
        let public = service.exposure() == "public-ok";
        one_of(service.value("exposure"), &EXPOSURES)
            && !(public && whole && service.is_admin_page())
    }

    fn has_good_names(&self, file: &str, service: &Descriptor) -> bool {
        let short = ["title", "icon", "group", "description", "health"]
            .iter()
            .all(|key| is_short(service.value(key), 160));
        let labels = service.value("names").map_or_else(
            || matches(self.label.as_ref(), file),
            |names| each(Some(names), |name| matches(self.label.as_ref(), name)),
        );
        short
            && labels
            && each(service.value("fqdn"), |name| {
                matches(self.fqdn.as_ref(), name)
            })
    }

    /// Lists of paths, and no path in two of them.
    fn has_good_paths(&self, service: &Descriptor) -> bool {
        let keys = ["public_paths", "blocked_paths", "auth_skip"];
        let is_path = |path: &str| matches(self.path.as_ref(), path) && !path.contains("..");
        if !keys.iter().all(|key| each(service.value(key), is_path)) {
            return false;
        }
        let lists = keys.map(|key| service.list(key));
        lists.iter().enumerate().all(|(place, list)| {
            let later = lists.iter().skip(place + 1);
            later
                .flatten()
                .all(|other| !list.iter().any(|path| path == other))
        })
    }

    fn header(&self, entry: &str) -> bool {
        entry.split_once(':').is_some_and(|(name, value)| {
            matches(self.header_name.as_ref(), name)
                && !REFUSED_HEADERS.contains(&name.to_ascii_lowercase().as_str())
                && matches(self.header_value.as_ref(), value.trim())
        })
    }

    /// Login, headers, the cleared offers, the admin flag and the wants.
    fn has_good_extras(&self, service: &Descriptor) -> bool {
        let login = one_of(service.value("auth"), &["authentik"])
            && (service.filled("auth_skip").is_none() || service.value("auth").is_some());
        let headers = ["request_headers", "response_headers"].iter().all(|key| {
            let value = service.value(key);
            each(value, |entry| self.header(entry)) && service.list(key).len() <= MAX_HEADERS
        });
        let cleared = each(service.value("cleared"), |key| CLEARABLE.contains(&key));
        let admin = service.value("admin").is_none_or(Value::is_bool);
        let wants = service.value("want").is_none_or(|want| {
            want.as_table().is_some_and(|table| {
                table
                    .iter()
                    .all(|(key, value)| WANTS.contains(&key.as_str()) && value.is_bool())
            })
        });
        login && headers && cleared && admin && wants
    }

    fn has_good_stats(&self, service: &Descriptor) -> bool {
        service.value("stats").is_none_or(|stats| {
            stats.as_array().is_some_and(|stats| {
                stats.len() <= MAX_STATS
                    && stats
                        .iter()
                        .all(|stat| stat.as_table().is_some_and(|stat| self.is_stat(stat)))
            })
        })
    }

    /// One `[[stats]]` table: it names a secret and never holds a value.
    fn is_stat(&self, stat: &Table) -> bool {
        let text = |key: &str| stat.get(key).and_then(Value::as_str);
        let label = text("label").is_some_and(|label| {
            (1..=24).contains(&label.chars().count()) && !label.chars().any(char::is_control)
        });
        let path = text("path").is_some_and(|path| {
            matches(self.stat_path.as_ref(), path)
                && !["//", "@", ".."].iter().any(|part| path.contains(part))
        });
        let pointers = ["pointer", "where"].iter().all(|key| {
            stat.get(*key).is_none_or(|value| {
                value.as_str().is_some_and(|pointer| {
                    matches(self.pointer.as_ref(), pointer) && pointer.chars().count() <= 200
                })
            })
        });
        let counted = one_of(stat.get("reduce"), &["count"])
            && (!stat.contains_key("where") || text("reduce") == Some("count"));
        let key = stat.get("secret").is_none_or(|value| {
            value
                .as_str()
                .is_some_and(|name| matches(self.secret.as_ref(), name))
        });
        stat.keys().all(|name| STAT_KEYS.contains(&name.as_str()))
            && text("kind") == Some("http-json")
            && label
            && path
            && pointers
            && counted
            && key
            && one_of(stat.get("auth"), &STAT_AUTHS)
            && stat.contains_key("secret") == stat.contains_key("auth")
            && is_short(stat.get("unit"), 8)
            && one_of(stat.get("format"), &STAT_FORMATS)
    }
}
