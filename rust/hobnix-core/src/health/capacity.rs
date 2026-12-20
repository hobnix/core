//! The capacity check: volumes that will be full in a few weeks, SSDs that are worn out, an upload cache that is not drained, a backup disk
//! that grows towards full (`capacity_problems` of scripts/lib/capacity.sh). The readings come from `state.sh usage` and the maths from
//! `forecast.py`, so the numbers are those of the script; the loops, the keys and the texts are here. Writing the readings (`capacity_record`)
//! stays in the script that runs every 15 minutes.

use super::Problem;
use super::space::is_mounted;
use crate::Result;
use crate::pools;
use crate::system::{CapacityKnobs, CapacityProbe, Host, Tool, WearEntry};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

/// A volume: its key, the bytes used and its size (the backup disk: percent and 100), as the script prints `_cap_volumes`.
struct Volume {
    key: String,
    used: String,
    size: String,
}

/// A whole number (`[[ x =~ ^[0-9]+$ ]]`).
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| character.is_ascii_digit())
}

/// `df -B1 --output=used,size <path> | tail -n1`, read as `read -r used size`.
fn df_row(host: &Host, path: &str) -> Result<Option<(String, String)>> {
    let text = host
        .storage_probe()
        .ask(Tool::Df, &["-B1", "--output=used,size", path])?
        .map(|answer| answer.text)
        .unwrap_or_default();
    let last = text
        .trim_end_matches('\n')
        .split('\n')
        .next_back()
        .unwrap_or_default();
    let mut words = last.split_whitespace();
    let used = words.next().unwrap_or_default();
    Ok(is_number(used).then(|| {
        (
            used.to_string(),
            words.next().unwrap_or_default().to_string(),
        )
    }))
}

/// The volumes that exist: the ZFS pools, the `SnapRAID` view, the system disk and the backup disk.
fn volumes(host: &Host) -> Result<Vec<Volume>> {
    let probe = host.storage_probe();
    let mut found = Vec::new();
    if probe.is_installed(Tool::Zpool)? {
        let rows = probe
            .ask(Tool::Zpool, &["list", "-Hp", "-o", "name,alloc,size"])?
            .map(|answer| answer.text)
            .unwrap_or_default();
        for row in rows.split('\n') {
            let mut words = row.split_whitespace();
            if let (Some(pool), Some(used)) =
                (words.next(), words.next().filter(|used| is_number(used)))
            {
                found.push(Volume {
                    key: format!("zfs:{pool}"),
                    used: used.to_string(),
                    size: words.next().unwrap_or_default().to_string(),
                });
            }
        }
    }
    if let Some(pool) = pools::pools(host)?
        .iter()
        .find(|pool| pool.kind == "snapraid")
    {
        let path = format!("/{}", pool.name);
        let row = if is_mounted(probe, &path)? {
            df_row(host, &path)?
        } else {
            None
        };
        if let Some((used, size)) = row {
            found.push(Volume {
                key: "bulk".to_string(),
                used,
                size,
            });
        }
    }
    if let Some((used, size)) = df_row(host, "/")? {
        found.push(Volume {
            key: "root".to_string(),
            used,
            size,
        });
    }
    let backup = host.health_state().backup_state_text()?.unwrap_or_default();
    let used = backup
        .split('\n')
        .find_map(|line| line.strip_prefix("used_pct="))
        .unwrap_or_default();
    if is_number(used) {
        found.push(Volume {
            key: "backup".to_string(),
            used: used.to_string(),
            size: "100".to_string(),
        });
    }
    Ok(found)
}

/// `_cap_human_days`.
fn human_days(days: i64) -> String {
    if days >= 90 {
        format!("{} months", days / 30)
    } else {
        format!("{days} days")
    }
}

/// What `forecast.py <word>` prints for the readings of a volume; "-" when it does not run.
fn forecast(
    probe: &dyn CapacityProbe,
    word: &str,
    knobs: &CapacityKnobs,
    history: &str,
) -> Result<String> {
    let (days, samples) = (knobs.min_days.to_string(), knobs.min_samples.to_string());
    let args = [word, "--min-days", &days, "--min-samples", &samples];
    Ok(probe
        .forecast(&args, history)?
        .unwrap_or_else(|| "-".to_string()))
}

/// Volumes that will be full in about a month.
fn forecasts(host: &Host, knobs: &CapacityKnobs, found: &mut Vec<Problem>) -> Result<()> {
    let probe = host.capacity_probe();
    for volume in volumes(host)? {
        let (Ok(used), Ok(size)) = (volume.used.parse::<i128>(), volume.size.parse::<i128>())
        else {
            continue;
        };
        if size == 0 {
            continue;
        }
        let percent = used * 100 / size;
        if percent < i128::from(knobs.min_fill) {
            continue;
        }
        let history = probe.usage_history(&volume.key)?;
        let days_text = forecast(probe, "days-to-full", knobs, &history)?;
        let Some(days) = is_number(&days_text)
            .then(|| days_text.parse::<i64>().ok())
            .flatten()
        else {
            continue;
        };
        if days > knobs.warn_days {
            continue;
        }
        let growth = forecast(probe, "growth-pct-per-day", knobs, &history)?;
        let (label, fix) = match volume.key.as_str() {
            "backup" => ("the backup disk".to_string(), "Free space: hs backup prune"),
            "bulk" => ("/bulk".to_string(), "Look at: hs pool"),
            "root" => ("the system disk".to_string(), "Look at: hs pool"),
            other => (
                other
                    .strip_prefix("zfs:")
                    .map_or_else(|| other.to_string(), |pool| format!("ZFS pool {pool}")),
                "Look at: hs pool",
            ),
        };
        let key = if days >= knobs.urgent_days {
            volume.key.clone()
        } else {
            format!("{}:urgent", volume.key)
        };
        found.push(Problem::new(
            format!("forecast:{key}"),
            format!(
                "{label} will be full in about {} at the growth of the last weeks ({growth} % of its size per day, now {percent} % full). {fix}",
                human_days(days)
            ),
        ));
    }
    Ok(())
}

/// The wear of an SSD in percent as text, or "-": what `smartctl -A` says through `forecast.py wear`. A `smartctl` that ends with another code
/// than 0 gives nothing, because the script's pipeline fails then.
fn wear_of(probe: &dyn CapacityProbe, device: &str) -> Result<String> {
    let Some(attributes) = probe.smart_attributes(device)? else {
        return Ok("-".to_string());
    };
    let worn = probe.forecast(&["wear"], &attributes)?.unwrap_or_default();
    Ok(if is_number(&worn) {
        worn
    } else {
        "-".to_string()
    })
}

/// SSDs that have used up much of their life (root only: `smartctl` reads nothing otherwise).
fn wear(host: &Host, now: i64, knobs: &CapacityKnobs, found: &mut Vec<Problem>) -> Result<()> {
    let probe = host.capacity_probe();
    if !(probe.is_root()? || knobs.is_smartctl_named) {
        return Ok(());
    }
    let mut kept: BTreeMap<String, (i64, String)> = BTreeMap::new();
    if knobs.wear_ttl > 0 {
        for entry in probe.wear_cache()? {
            kept.insert(entry.device, (entry.read_at, entry.value));
        }
    }
    let devices: Vec<String> = probe
        .ssd_names()?
        .into_iter()
        .filter(|device| !device.is_empty())
        .collect();
    let mut is_fresh = false;
    for device in &devices {
        let value = match kept.get(device) {
            Some((read_at, value)) if knobs.wear_ttl > 0 && now - read_at < knobs.wear_ttl => {
                value.clone()
            }
            _ => {
                let value = wear_of(probe, device)?;
                kept.insert(device.clone(), (now, value.clone()));
                is_fresh = true;
                value
            }
        };
        let Some(used) = is_number(&value)
            .then(|| value.parse::<i64>().ok())
            .flatten()
        else {
            continue;
        };
        if used >= knobs.wear_high {
            found.push(Problem::new(
                format!("ssd:{device}:wear-high"),
                format!("SSD {device} has used {value} % of its rated life: replace it soon. Details: hs disk {device} health"),
            ));
        } else if used >= knobs.wear {
            found.push(Problem::new(
                format!("ssd:{device}:wear"),
                format!("SSD {device} has used {value} % of its rated life: plan a replacement. Details: hs disk {device} health"),
            ));
        }
    }
    if is_fresh && knobs.wear_ttl > 0 {
        let entries: Vec<WearEntry> = devices
            .iter()
            .filter_map(|device| {
                kept.get(device).map(|(read_at, value)| WearEntry {
                    device: device.clone(),
                    read_at: *read_at,
                    value: value.clone(),
                })
            })
            .collect();
        probe.keep_wear(&entries)?;
    }
    Ok(())
}

/// An upload cache that is not drained: the mover runs when the cache is full or after a sync; a file that has waited two days means it did not.
fn cache_backlog(
    host: &Host,
    now: i64,
    knobs: &CapacityKnobs,
    found: &mut Vec<Problem>,
) -> Result<()> {
    let probe = host.capacity_probe();
    let cache = knobs.cache_folder.as_deref().unwrap_or("/mnt/bulk/cache");
    if !probe.is_folder(cache)?
        || !(is_mounted(host.storage_probe(), cache)? || knobs.cache_folder.is_some())
    {
        return Ok(());
    }
    let Some(oldest) = probe.oldest_file_seconds(cache)? else {
        return Ok(());
    };
    let (now_text, oldest_text) = (now.to_string(), oldest.to_string());
    let Some(hours) = probe.forecast(&["cache-age-hours", &now_text, &oldest_text], "")? else {
        return Ok(());
    };
    // `[[ "$hours" =~ ^[0-9]+ ]] && [ "${hours%.*}" -ge 48 ]`
    let whole = hours.split('.').next().unwrap_or_default();
    if hours.starts_with(|digit: char| digit.is_ascii_digit())
        && whole
            .parse::<i64>()
            .is_ok_and(|waited| waited >= knobs.cache_hours)
    {
        found.push(Problem::new(
            "space:cache-backlog",
            format!("uploads have been waiting in the SSD cache for {whole} hours: the mover is not draining it. Details: hs cache-mover"),
        ));
    }
    Ok(())
}

/// Capacity and trends.
pub(super) fn capacity(host: &Host, now: i64) -> Result<Vec<Problem>> {
    let knobs = host.capacity_probe().knobs()?;
    let mut found = Vec::new();
    forecasts(host, &knobs, &mut found)?;
    wear(host, now, &knobs, &mut found)?;
    cache_backlog(host, now, &knobs, &mut found)?;
    Ok(found)
}
