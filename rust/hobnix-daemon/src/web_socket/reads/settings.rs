//! The knobs of the read cache, with the names and defaults of web-serve.py `Config`.

use std::time::Duration;

/// How the cache and the warm-up behave.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadSettings {
    /// A cached read may be given up to `ttl * stale_factor` (and `stale_max`) old while it is read again (`HS_WEB_STALE_FACTOR`).
    pub stale_factor: f64,
    /// The longest an answer is shown stale, in seconds (`HS_WEB_STALE_MAX`).
    pub stale_max: f64,
    /// Keep every read without arguments warm, not only the common ones (`HS_WEB_WARM_ALL`).
    pub warm_all: bool,
    /// Such a read that nobody asked for is read again at most this often, in seconds (`HS_WEB_WARM_IDLE_TTL`).
    pub warm_idle_ttl: f64,
    /// A read somebody asked for stays in the warm-up for this long, in seconds (`HS_WEB_SEEN_FOR`).
    pub seen_for: f64,
    /// The warm-up runs while a read was asked within this many seconds (`HS_WEB_WARM_ACTIVE`).
    pub warm_active: f64,
    /// The pause between two warm-up reads (`HS_WEB_WARM_PAUSE`).
    pub warm_pause: Duration,
}

impl Default for ReadSettings {
    fn default() -> ReadSettings {
        ReadSettings {
            stale_factor: 40.0,
            stale_max: 1800.0,
            warm_all: false,
            warm_idle_ttl: 120.0,
            seen_for: 1800.0,
            warm_active: 300.0,
            warm_pause: Duration::from_millis(200),
        }
    }
}

impl ReadSettings {
    /// The settings through `var`; a value that is not a number is the default.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> ReadSettings {
        let default = ReadSettings::default();
        let number = |name: &str, fallback: f64| {
            var(name)
                .and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(fallback)
        };
        ReadSettings {
            stale_factor: number("HS_WEB_STALE_FACTOR", default.stale_factor),
            stale_max: number("HS_WEB_STALE_MAX", default.stale_max),
            warm_all: var("HS_WEB_WARM_ALL").is_some_and(|value| value == "1"),
            warm_idle_ttl: number("HS_WEB_WARM_IDLE_TTL", default.warm_idle_ttl),
            seen_for: number("HS_WEB_SEEN_FOR", default.seen_for),
            warm_active: number("HS_WEB_WARM_ACTIVE", default.warm_active),
            warm_pause: Duration::from_secs_f64(number("HS_WEB_WARM_PAUSE", 0.2)),
        }
    }

    /// The settings of this process's environment.
    pub fn from_env() -> ReadSettings {
        ReadSettings::from_vars(|name| std::env::var(name).ok())
    }
}
