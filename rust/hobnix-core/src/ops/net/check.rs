//! The six rows of `netcheck_rows` (scripts/lib/netcheck.sh): an item that cannot work after an earlier failure fails too.

use super::row;
use crate::Result;
use crate::jobs::format_iso;
use crate::system::Host;

/// A clock before 2026 is wrong.
const EARLIEST_TIME: i64 = 1_767_225_600;

/// The rows `item TAB state TAB value TAB fix`.
pub(super) fn lines(host: &Host) -> Result<String> {
    let mut lines = String::new();
    let mut first = link_and_wireless(host, &mut lines)?;
    first = address(host, first, &mut lines);
    first = route(host, first, &mut lines);
    dns(host, first, &mut lines);
    clock(host, &mut lines);
    Ok(lines)
}

/// The rows `link` and `wireless`; the answer is the item that failed first.
fn link_and_wireless(host: &Host, lines: &mut String) -> Result<Option<&'static str>> {
    let reads = host.net_reads();
    let (mut up, mut wired, mut wireless) = (Vec::new(), Vec::new(), Vec::new());
    for card in reads.cards() {
        if host.net_cards().has_cable(&card)? {
            up.push(card.clone());
        }
        if reads.is_wireless(&card) {
            wireless.push(card);
        } else {
            wired.push(card);
        }
    }
    let first = up.is_empty().then_some("link");
    if up.is_empty() {
        let fix = "Connect a network cable between this server and the router.";
        row(lines, &["link", "fail", "-", fix]);
    } else {
        row(lines, &["link", "ok", &up.join(", "), "-"]);
    }
    if !wireless.is_empty() && wired.is_empty() {
        let names = wireless.join(", ");
        row(
            lines,
            &["wireless", "warn", &names, "a server needs a cable"],
        );
    } else {
        row(lines, &["wireless", "ok", "-", "-"]);
    }
    Ok(first)
}

/// A row that fails only because an earlier one did.
fn blocked(item: &str, first: &str, lines: &mut String) {
    let fix = format!("Fix the {first} first.");
    row(lines, &[item, "fail", "-", &fix]);
}

/// The word after `word` in a line of `ip`.
fn after<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let mut words = line.split_whitespace();
    words.by_ref().find(|&found| found == word)?;
    words.next()
}

fn address(host: &Host, first: Option<&'static str>, lines: &mut String) -> Option<&'static str> {
    if let Some(first) = first {
        blocked("address", first, lines);
        return Some(first);
    }
    let reads = host.net_reads();
    // the address of the card the default route uses, without a route the first one
    let route = reads.default_route();
    let of_route = route
        .lines()
        .find_map(|line| after(line, "dev"))
        .map(|device| reads.global_addresses(Some(device)))
        .filter(|text| !text.trim_end().is_empty());
    let addresses = of_route.unwrap_or_else(|| reads.global_addresses(None));
    let Some(line) = addresses.lines().next().filter(|line| !line.is_empty()) else {
        let fix = "No address was given: DHCP is off on the router, or the router does not answer.";
        row(lines, &["address", "fail", "-", fix]);
        return Some("address");
    };
    let mut words = line.split_whitespace().skip(1);
    let device = words.next().unwrap_or("");
    let network = words.nth(1).unwrap_or("");
    let value = format!("{network} on {device}");
    let fix = if line.contains("dynamic") {
        "reserve this address on your router"
    } else {
        "-"
    };
    row(lines, &["address", "ok", &value, fix]);
    None
}

fn route(host: &Host, first: Option<&'static str>, lines: &mut String) -> Option<&'static str> {
    if let Some(first) = first {
        blocked("route", first, lines);
        return Some(first);
    }
    let text = host.net_reads().default_route();
    let line = text.lines().next().unwrap_or("");
    let via = after(line, "via");
    let device = after(line, "dev");
    let value = match (via, device) {
        (Some(via), device) => format!("{via} on {}", device.unwrap_or("")),
        (None, Some(device)) => format!("on {device}"),
        (None, None) => {
            let fix = "There is an address but no default route: check that the router hands out a gateway (DHCP).";
            row(lines, &["route", "fail", "-", fix]);
            return Some("route");
        }
    };
    row(lines, &["route", "ok", &value, "-"]);
    None
}

fn dns(host: &Host, first: Option<&'static str>, lines: &mut String) {
    if let Some(first) = first {
        blocked("dns", first, lines);
        return;
    }
    let name = host.net_reads().check_host();
    if let Some(address) = host.net_reads().resolve(&name) {
        let value = format!("{name} is {address}");
        row(lines, &["dns", "ok", &value, "-"]);
    } else {
        let fix = format!(
            "The name {name} does not resolve: check the router DNS or the internet connection."
        );
        row(lines, &["dns", "fail", "-", &fix]);
    }
}

fn clock(host: &Host, lines: &mut String) {
    let believable = host
        .net_reads()
        .check_time()
        .filter(|&now| now >= EARLIEST_TIME);
    if let Some(now) = believable {
        row(lines, &["clock", "ok", &minute_of(now), "-"]);
    } else {
        let fix = r#"The clock is wrong (before 2026): set it with date -s "YYYY-MM-DD HH:MM:SS"."#;
        row(lines, &["clock", "fail", "-", fix]);
    }
}

/// `date -u '+%Y-%m-%d %H:%M UTC'`.
fn minute_of(seconds: i64) -> String {
    let iso = format_iso(seconds);
    let (date, time) = iso.split_once('T').unwrap_or((&iso, ""));
    let minute = time.rsplit_once(':').map_or(time, |(minute, _)| minute);
    format!("{date} {minute} UTC")
}
