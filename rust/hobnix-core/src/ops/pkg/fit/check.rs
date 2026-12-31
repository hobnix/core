//! The comparison of what a package states with what the server has: the lines of one package and its verdict.

use super::server::Server;
use crate::system::Graphics;

/// What a card states; `-` is not stated, `?` cannot be told.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stated<'card> {
    pub(super) needs: &'card str,
    pub(super) ram_mb: &'card str,
    pub(super) disk_gb: &'card str,
    pub(super) uses_gpu: bool,
}

/// A card that was not read.
const UNREAD: Stated<'static> = Stated {
    needs: "?",
    ram_mb: "?",
    disk_gb: "?",
    uses_gpu: false,
};

/// One check of one package.
pub(super) struct Row {
    pub(super) check: String,
    pub(super) level: &'static str,
    pub(super) need: String,
    pub(super) have: String,
    pub(super) total: String,
}

fn row(check: &str, level: &'static str, need: &str, have: &str) -> Row {
    Row {
        check: check.to_string(),
        level,
        need: need.to_string(),
        have: have.to_string(),
        total: "-".to_string(),
    }
}

fn shown(number: Option<u64>) -> String {
    number.map_or_else(|| "-".to_string(), |number| number.to_string())
}

/// A number of at most 18 digits.
fn number(text: &str) -> Option<u64> {
    let is_number =
        (1..=18).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().ok())?
}

/// The bytes a stated size asks for and, when it cannot be compared, the level that says why.
fn needed(stated: &str, unit: u64) -> Result<u64, &'static str> {
    if stated == "?" {
        return Err("unknown");
    }
    number(stated)
        .map(|size| size.saturating_mul(unit))
        .ok_or("unstated")
}

fn memory_row(stated: &str, server: &Server) -> Row {
    let need = needed(stated, 1 << 20);
    let level = match (need, server.memory) {
        (Err(level), _) => level,
        (Ok(_), None) => "unknown",
        (Ok(need), Some((total, _))) if need > total => "no",
        (Ok(need), Some((_, available))) if need > available => "note",
        (Ok(_), Some(_)) => "ok",
    };
    Row {
        check: "memory".to_string(),
        level,
        need: shown(need.ok()),
        have: shown(server.memory.map(|(_, available)| available)),
        total: shown(server.memory.map(|(total, _)| total)),
    }
}

fn disk_row(stated: &str, server: &Server) -> Row {
    let need = needed(stated, 1 << 30);
    let level = match (need, server.disk_free) {
        (Err(level), _) => level,
        (Ok(_), None) => "unknown",
        (Ok(need), Some(free)) if need > free => "no",
        (Ok(_), Some(_)) => "ok",
    };
    Row {
        check: "disk".to_string(),
        level,
        need: shown(need.ok()),
        have: shown(server.disk_free),
        total: shown(server.disk_total),
    }
}

fn gpu_row(server: &Server) -> Row {
    let have = match server.graphics {
        Some(Graphics::Nvidia) => "nvidia",
        Some(Graphics::Other) => "other",
        Some(Graphics::None) => "none",
        None => "-",
    };
    let level = if server.graphics == Some(Graphics::Nvidia) {
        "ok"
    } else {
        "note"
    };
    row("gpu", level, "-", have)
}

/// The line of one word of `needs`.
fn need_row(word: &str, server: &Server) -> Row {
    let present = match word {
        "share" => return row("share", "ok", "share", "-"),
        "docker" => server.has_docker,
        "tailscale" => Some(server.has_tailscale),
        _ => return row("need", "no", word, "-"),
    };
    match present {
        Some(true) => row(word, "ok", word, "present"),
        Some(false) => row(word, "note", word, "missing"),
        None => row(word, "unknown", word, "-"),
    }
}

/// The words of `needs` as `read -ra` of bash splits them at commas: a last empty word is none.
fn words(needs: &str) -> impl Iterator<Item = &str> {
    let listed = !matches!(needs, "-" | "?" | "");
    needs
        .strip_suffix(',')
        .unwrap_or(needs)
        .split(',')
        .filter(move |_| listed)
}

/// The verdict of a package and its lines, in the order of the script.
pub(super) fn rows_of(
    stated: Option<&Stated<'_>>,
    waits: bool,
    server: &Server,
) -> (&'static str, Vec<Row>) {
    let stated = stated.copied().unwrap_or(UNREAD);
    let mut rows = Vec::new();
    if waits {
        rows.push(row("core", "no", "-", "-"));
    }
    let memory = memory_row(stated.ram_mb, server);
    let disk = disk_row(stated.disk_gb, server);
    let (memory_level, disk_level) = (memory.level, disk.level);
    rows.push(memory);
    rows.push(disk);
    if stated.uses_gpu {
        rows.push(gpu_row(server));
    }
    rows.extend(words(stated.needs).map(|word| need_row(word, server)));
    let any = |level: &str| rows.iter().any(|row| row.level == level);
    let verdict = if any("no") {
        "no"
    } else if memory_level == "unknown" || disk_level == "unknown" {
        "unknown"
    } else if memory_level == "unstated" && disk_level == "unstated" {
        "unstated"
    } else if any("note") || any("unknown") {
        "note"
    } else {
        "fits"
    };
    (verdict, rows)
}
