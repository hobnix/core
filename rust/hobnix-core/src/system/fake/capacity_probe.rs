//! A fake of the capacity questions: what a test puts in is what it gets.

use crate::system::capacity_probe::{CapacityKnobs, CapacityProbe, WearEntry};
use crate::system::error::SystemError;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// The fake [`CapacityProbe`].
#[derive(Debug, Clone)]
pub struct FakeCapacityProbe {
    /// The knobs; the standard ones when not changed.
    pub knobs: CapacityKnobs,
    /// The readings of a volume, by its key.
    pub history: BTreeMap<String, String>,
    /// What the forecast says to a call, by its first word (`days-to-full`, `growth-pct-per-day`, `wear`, `cache-age-hours`).
    pub forecasts: BTreeMap<String, String>,
    /// All memory and what is available, in bytes.
    pub memory: Option<(u64, u64)>,
    /// The names of the SSDs.
    pub ssds: Vec<String>,
    /// What `smartctl -A` prints by device; None is a failure.
    pub smart: BTreeMap<String, String>,
    /// The kept readings of the wear.
    pub cached: Vec<WearEntry>,
    /// What was kept by a run.
    pub kept: Arc<Mutex<Vec<WearEntry>>>,
    /// Whether this runs as root.
    pub is_root: bool,
    /// When the oldest file of the cache folder was last changed.
    pub oldest: Option<i64>,
    /// The folders that exist.
    pub folders: Vec<String>,
}

impl Default for FakeCapacityProbe {
    fn default() -> FakeCapacityProbe {
        FakeCapacityProbe {
            memory: None,
            knobs: CapacityKnobs {
                warn_days: 30,
                min_fill: 60,
                urgent_days: 7,
                min_days: 3,
                min_samples: 6,
                wear: 80,
                wear_high: 95,
                cache_hours: 48,
                cache_folder: None,
                wear_ttl: 0,
                is_smartctl_named: false,
            },
            history: BTreeMap::new(),
            forecasts: BTreeMap::new(),
            ssds: Vec::new(),
            smart: BTreeMap::new(),
            cached: Vec::new(),
            kept: Arc::new(Mutex::new(Vec::new())),
            is_root: true,
            oldest: None,
            folders: Vec::new(),
        }
    }
}

impl CapacityProbe for FakeCapacityProbe {
    fn knobs(&self) -> Result<CapacityKnobs, SystemError> {
        Ok(self.knobs.clone())
    }

    fn memory(&self) -> Result<Option<(u64, u64)>, SystemError> {
        Ok(self.memory)
    }

    fn usage_history(&self, volume: &str) -> Result<String, SystemError> {
        Ok(self.history.get(volume).cloned().unwrap_or_default())
    }

    fn forecast(&self, args: &[&str], _input: &str) -> Result<Option<String>, SystemError> {
        Ok(args
            .first()
            .and_then(|word| self.forecasts.get(*word))
            .cloned())
    }

    fn ssd_names(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.ssds.clone())
    }

    fn smart_attributes(&self, device: &str) -> Result<Option<String>, SystemError> {
        Ok(self.smart.get(device).cloned())
    }

    fn wear_cache(&self) -> Result<Vec<WearEntry>, SystemError> {
        Ok(self.cached.clone())
    }

    fn keep_wear(&self, entries: &[WearEntry]) -> Result<(), SystemError> {
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) = entries.to_vec();
        Ok(())
    }

    fn is_root(&self) -> Result<bool, SystemError> {
        Ok(self.is_root)
    }

    fn oldest_file_seconds(&self, _folder: &str) -> Result<Option<i64>, SystemError> {
        Ok(self.oldest)
    }

    fn is_folder(&self, folder: &str) -> Result<bool, SystemError> {
        Ok(self.folders.iter().any(|candidate| candidate == folder))
    }
}
