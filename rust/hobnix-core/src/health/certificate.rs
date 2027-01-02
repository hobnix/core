//! The check of the certificate of the domain controller (scripts/health-check.sh), only where its instance runs.

use super::Problem;
use crate::Result;
use crate::jobs::timestamp::days_from_civil;
use crate::locks::InstanceName;
use crate::ops::users::domain::controller_name;
use crate::system::Host;
use std::time::Duration;

#[cfg(test)]
mod tests;

/// Report the certificate this many days before it expires (`cert_days`).
const WARN_DAYS: i64 = 30;
/// `timeout 30`: a hanging container never blocks the whole check.
const TIME_LIMIT: Duration = Duration::from_secs(30);
/// The certificate that Samba serves.
const CERTIFICATE: &str = "/var/lib/samba/private/tls/cert.pem";
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `date -d "$end" +%s` for what `openssl x509 -enddate` prints (`Dec  5 23:59:59 2026 GMT`); None for any other shape.
pub(crate) fn seconds_of(text: &str) -> Option<i64> {
    let mut words = text.split_whitespace();
    let month = words.next()?;
    let day: i64 = words.next()?.parse().ok()?;
    let clock = words.next()?;
    let year: i64 = words.next()?.parse().ok()?;
    if words.next()? != "GMT" || words.next().is_some() {
        return None;
    }
    let month = i64::try_from(
        MONTHS
            .iter()
            .position(|name| name.eq_ignore_ascii_case(month))?,
    )
    .ok()?
        + 1;
    let mut parts = clock.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let second: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some()
        || !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..61).contains(&second)
    {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

/// The certificate of the domain controller has expired or is about to.
pub(super) fn certificate(host: &Host, now: i64) -> Result<Vec<Problem>> {
    let name = controller_name(host)?;
    // an Incus that does not answer is a server without instances
    let running = host
        .incus()
        .instances()
        .unwrap_or_default()
        .into_iter()
        .any(|instance| instance.name == name && instance.status.as_deref() == Some("Running"));
    let Ok(instance) = InstanceName::try_from(name.clone()) else {
        return Ok(Vec::new());
    };
    if !running {
        return Ok(Vec::new());
    }
    let answer = host
        .incus()
        .exec_within(
            &instance,
            &["openssl", "x509", "-enddate", "-noout", "-in", CERTIFICATE],
            TIME_LIMIT,
        )
        .unwrap_or_default();
    // `sed -n 's/^notAfter=//p'`
    let Some(ends) = answer
        .split('\n')
        .find_map(|line| line.strip_prefix("notAfter="))
        .and_then(seconds_of)
    else {
        return Ok(Vec::new());
    };
    let key = format!("cert:{name}");
    let what = format!("the domain controller's certificate ({name})");
    if ends <= now {
        return Ok(vec![Problem::new(key, format!("{what} has expired"))]);
    }
    let days = (ends - now) / 86_400;
    if days < WARN_DAYS {
        return Ok(vec![Problem::new(
            key,
            format!("{what} expires in {days} day(s)"),
        )]);
    }
    Ok(Vec::new())
}
