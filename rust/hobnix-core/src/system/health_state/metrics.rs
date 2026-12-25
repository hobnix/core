//! The numbers for Prometheus (`hs.prom`), which scripts/health-check.sh writes at every run, a dry run too, where the folder can be written:
//! the problems counted, the time of the check, the last sync of the parity and the uploads that wait in the cache.

use super::HealthFiles;
use crate::system::config::Config;
use crate::system::error::SystemName;
use crate::system::process::{self, Call, Stderr, Stdin, Streams};
use crate::system::writable::is_writable;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

/// Where the numbers go, and what they are read from.
#[derive(Debug)]
pub(super) struct MetricPaths {
    pub(super) folder: PathBuf,
    pub(super) snapraid_content: PathBuf,
    pub(super) cache_mount: PathBuf,
}

impl MetricPaths {
    /// `HS_METRICS_DIR`, `HS_SNAPRAID_CONTENT` and `HS_CACHE_MOUNT` are the test knobs of scripts/health-check.sh.
    pub(super) fn new(config: &Config) -> MetricPaths {
        let path =
            |name: &str, default: &str| PathBuf::from(config.filled(name).unwrap_or(default));
        MetricPaths {
            folder: path("HS_METRICS_DIR", "/var/lib/hs/metrics"),
            snapraid_content: path("HS_SNAPRAID_CONTENT", "/var/lib/snapraid/snapraid.content"),
            cache_mount: path("HS_CACHE_MOUNT", "/mnt/bulk/cache"),
        }
    }
}

impl HealthFiles {
    /// `df -B1 --output=used <cache> | tail -n1 | tr -dc '0-9'`.
    fn cache_waiting_bytes(&self) -> String {
        let Some(program) = self.df.as_ref() else {
            return String::new();
        };
        let cache = self.metrics.cache_mount.display().to_string();
        let call = Call {
            program,
            args: &["-B1", "--output=used", &cache],
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(Duration::from_secs(10)),
            output_limit: 1 << 12,
            run_as: None,
        };
        process::run(&call, SystemName::Health, "run", "df")
            .map(|finished| {
                let text = String::from_utf8_lossy(&finished.stdout).into_owned();
                let last = text.trim_end_matches('\n').rsplit('\n').next();
                last.unwrap_or_default()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `stat -c %Y <file>`: when the file was last changed, in seconds.
    fn changed_seconds(&self) -> String {
        fs::metadata(&self.metrics.snapraid_content)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_secs().to_string())
            .unwrap_or_default()
    }

    /// The text of `hs.prom`.
    fn metrics_text(&self, problems: usize, now: i64) -> String {
        let mut lines = vec![
            "# HELP hs_problems Problems found by hs health at its last run".to_string(),
            "# TYPE hs_problems gauge".to_string(),
            format!("hs_problems {problems}"),
            "# TYPE hs_health_check_timestamp_seconds gauge".to_string(),
            format!("hs_health_check_timestamp_seconds {now}"),
        ];
        if fs::metadata(&self.metrics.snapraid_content).is_ok() {
            lines.extend([
                "# HELP hs_snapraid_last_sync_timestamp_seconds When the parity was last updated"
                    .to_string(),
                "# TYPE hs_snapraid_last_sync_timestamp_seconds gauge".to_string(),
                format!(
                    "hs_snapraid_last_sync_timestamp_seconds {}",
                    self.changed_seconds()
                ),
            ]);
        }
        if self.is_mountpoint(&self.metrics.cache_mount) {
            lines.extend([
                "# HELP hs_cache_waiting_bytes Uploads in the SSD cache that are not on the data disks yet".to_string(),
                "# TYPE hs_cache_waiting_bytes gauge".to_string(),
                format!("hs_cache_waiting_bytes {}", self.cache_waiting_bytes()),
            ]);
        }
        lines.push(String::new());
        lines.join("\n")
    }

    /// `[ -d dir ] && [ -w dir ] && { ... } > hs.prom.tmp && mv hs.prom.tmp hs.prom`: nothing when the folder is missing or not writable; a
    /// write that fails leaves the file as it was.
    pub(super) fn write_prom(&self, problems: usize, now: i64) {
        let folder = &self.metrics.folder;
        if !fs::metadata(folder).is_ok_and(|meta| meta.is_dir()) || !is_writable(folder) {
            return;
        }
        let staged = folder.join("hs.prom.tmp");
        if fs::write(&staged, self.metrics_text(problems, now)).is_ok() {
            drop(fs::rename(&staged, folder.join("hs.prom")));
        }
    }
}
