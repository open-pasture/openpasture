//! Timestamps. Stored as RFC 3339 UTC text with milliseconds so they sort as
//! text; telemetry also stores unix milliseconds in `t`.

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Offset, SubsecRound, TimeZone, Utc};

/// A farm's wall-clock time as an instant. Every farm-local time goes through
/// here, so a brief, quiet hours, a schedule and a report agree on the clock
/// changes (RFC 5545 §3.3.5): in the hour the clocks go back through, the
/// earlier of the two; in the gap they skip, the time read with the offset in
/// force before the gap, so 02:30 on a spring-forward night is 03:30 and a
/// skipped midnight is 01:00.
#[allow(clippy::disallowed_methods)] // The one place that resolves a local time.
pub fn local_to_utc<Z: TimeZone>(tz: &Z, local: NaiveDateTime) -> DateTime<Utc> {
    if let Some(t) = tz.from_local_datetime(&local).earliest() {
        return t.with_timezone(&Utc);
    }
    // In a gap: the offset of the last wall-clock time before it.
    for back in 1..=48 {
        if let Some(t) = tz.from_local_datetime(&(local - Duration::minutes(30 * back))).latest() {
            return (local - t.offset().fix()).and_utc();
        }
    }
    local.and_utc()
}

/// The instant farm-local `day` begins (01:00 where the clocks skip midnight).
pub fn local_midnight<Z: TimeZone>(tz: &Z, day: NaiveDate) -> DateTime<Utc> {
    local_to_utc(tz, day.and_time(chrono::NaiveTime::MIN))
}

/// Now, truncated to milliseconds so it round-trips through the database.
pub fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(3)
}

/// Database text form: `2026-09-26T12:00:00.000Z`.
pub fn to_db(t: &DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn from_db(s: &str) -> anyhow::Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(s)?.with_timezone(&Utc))
}

pub fn opt_from_db(s: Option<String>) -> anyhow::Result<Option<DateTime<Utc>>> {
    s.as_deref().map(from_db).transpose()
}

pub fn unix_ms(t: &DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

pub fn from_unix_ms(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or_default()
}
