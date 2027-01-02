//! The wishes against the routes there are.

use super::Line;
use super::hosts::Plan;
use std::collections::BTreeSet;

impl Plan<'_> {
    /// The longest other path of another service on this host that `path` lies inside (not the root), as a note.
    fn nested(&self, host: &str, path: &str, name: &str) -> String {
        let mut best: Option<(&str, &str)> = None;
        for want in &self.wants {
            let (other_host, outer) = (&want.place.0, want.place.1.as_str());
            let inside = format!("{}/", outer.trim_end_matches('/'));
            let is_other = other_host == host && want.service != name && outer != "/";
            if is_other
                && path.starts_with(&inside)
                && best.is_none_or(|(longest, _)| outer.len() > longest.len())
            {
                best = Some((outer, &want.service));
            }
        }
        best.map_or_else(String::new, |(outer, owner)| {
            format!("inside {outer} of {owner}: the longer path wins")
        })
    }

    fn beaten_by_record(&self, host: &str) -> Option<String> {
        self.explicit.get(host).map(|record| {
            format!(
                "an explicit DNS record {host} beats the wildcard: this name goes straight to {record}, not through the gateway"
            )
        })
    }

    /// One line per wish: `confirm` or `add`, `change`, `ok`.
    pub(super) fn compare(&mut self) {
        let mut lines = Vec::new();
        for want in &self.wants {
            let (host, path) = (want.place.0.as_str(), want.place.1.as_str());
            self.claimed.insert(want.place.clone());
            let nested = self.nested(host, path, &want.service);
            let joined = |first: String| {
                let parts = [first, nested.clone()];
                let filled: Vec<String> =
                    parts.into_iter().filter(|part| !part.is_empty()).collect();
                filled.join("; ")
            };
            let owned = self.owned.contains(&want.place);
            let now = self.have.iter().find(|(place, _)| *place == want.place);
            let (act, note) = match now {
                None => {
                    let act = if self.proxy.is_public {
                        "confirm"
                    } else {
                        "add"
                    };
                    let usual = if self.proxy.is_public {
                        "public-ok on a public proxy: needs a typed confirmation".to_string()
                    } else {
                        String::new()
                    };
                    (act, joined(self.beaten_by_record(host).unwrap_or(usual)))
                }
                Some((_, held)) if *held != want.target => {
                    let adopt = if owned {
                        ""
                    } else {
                        "; not made by hs: adopt it first (hs services adopt)"
                    };
                    ("change", joined(format!("now {held}{adopt}")))
                }
                Some(_) => {
                    let usual = if owned {
                        String::new()
                    } else {
                        "not adopted (hs services adopt)".to_string()
                    };
                    ("ok", joined(self.beaten_by_record(host).unwrap_or(usual)))
                }
            };
            let at = [host, path];
            lines.push(Line::new(act, at, &want.target, &want.service, note));
        }
        self.lines.extend(lines);
    }

    /// The routes no service speaks for: `remove` what hs made, `unmanaged` what it did not.
    pub(super) fn leftovers(&mut self) {
        let mut left: Vec<_> = self
            .have
            .iter()
            .filter(|(place, _)| !self.claimed.contains(place))
            .collect();
        left.sort();
        let lines: Vec<Line> = left
            .into_iter()
            .map(|(place, target)| {
                let at = [place.0.as_str(), place.1.as_str()];
                let (act, note) = if self.owned.contains(place) {
                    ("remove", "made by hs and no service wants it any more")
                } else if place.0 == "*" {
                    ("unmanaged", "the default site of the proxy")
                } else {
                    ("unmanaged", "no service owns this route")
                };
                Line::new(act, at, target, "-", note.to_string())
            })
            .collect();
        self.lines.extend(lines);
    }

    /// The spec lines a host file should have: every route that won, then logins and headers (a header name said twice: the last).
    fn spec_lines(&self, host: &str) -> BTreeSet<String> {
        let routes = self.wants.iter().filter(|want| want.place.0 == host);
        let mut lines: BTreeSet<String> = routes
            .map(|want| {
                let fields = ["route", &want.service, &want.place.1, &want.target];
                fields.join("\t")
            })
            .collect();
        let mut headers: Vec<(Vec<String>, String)> = Vec::new();
        for fields in self.extras.get(host).into_iter().flatten() {
            match fields.as_slice() {
                [kind, service, header, _] if kind == "reqh" || kind == "resh" => {
                    let key = vec![kind.clone(), service.clone(), header.to_lowercase()];
                    let line = fields.join("\t");
                    match headers.iter_mut().find(|(known, _)| *known == key) {
                        Some((_, old)) => *old = line,
                        None => headers.push((key, line)),
                    }
                }
                _ => {
                    lines.insert(fields.join("\t"));
                }
            }
        }
        lines.extend(headers.into_iter().map(|(_, line)| line));
        lines
    }

    /// A host whose routes are all fine but whose file says something else about logins or headers.
    pub(super) fn differing_hosts(&mut self) {
        let Some(written) = &self.specs else {
            return;
        };
        let wanted: BTreeSet<&str> = self
            .wants
            .iter()
            .map(|want| want.place.0.as_str())
            .collect();
        let hosts: BTreeSet<&str> = wanted
            .iter()
            .copied()
            .chain(written.keys().map(String::as_str))
            .collect();
        let mut lines = Vec::new();
        for host in hosts {
            let mut said = self
                .lines
                .iter()
                .filter(|line| line.host.split(',').any(|one| one == host))
                .peekable();
            let quiet = said.peek().is_none() || said.any(|line| line.act != "ok");
            let should = if wanted.contains(host) {
                self.spec_lines(host)
            } else {
                BTreeSet::new()
            };
            if quiet || written.get(host).cloned().unwrap_or_default() == should {
                continue;
            }
            let on_host = || self.wants.iter().filter(|want| want.place.0 == host);
            let root = on_host().find(|want| want.place.1 == "/");
            let first = on_host().next().map_or("-", |want| want.service.as_str());
            let target = root.map_or("-", |want| want.target.as_str());
            let service = root.map_or(first, |want| want.service.as_str());
            let note = "login or headers differ (hs services plan shows the rule)".to_string();
            lines.push(Line::new("change", [host, "/"], target, service, note));
        }
        self.lines.extend(lines);
    }
}
