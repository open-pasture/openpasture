//! One rule for farm-local times across the clock changes (`op_core::time::local_to_utc`).

use chrono::{NaiveDate, NaiveDateTime};
use chrono_tz::{America, Australia};
use op_core::time::{local_midnight, local_to_utc, to_db};

fn local(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

#[test]
fn an_ordinary_time_is_its_one_instant() {
    assert_eq!(to_db(&local_to_utc(&America::Chicago, local("2025-07-01 06:00"))), "2025-07-01T11:00:00.000Z");
}

#[test]
fn the_repeated_hour_reads_as_its_first_pass() {
    // Chicago goes back from 02:00 CDT to 01:00 CST: 01:30 happens twice.
    assert_eq!(to_db(&local_to_utc(&America::Chicago, local("2025-11-02 01:30"))), "2025-11-02T06:30:00.000Z");
}

#[test]
fn a_skipped_time_reads_with_the_offset_before_the_gap() {
    // Chicago skips 02:00-03:00 CDT: 02:30 is 03:30 CDT, as the +1 h the brief and quiet hours used.
    assert_eq!(to_db(&local_to_utc(&America::Chicago, local("2025-03-09 02:30"))), "2025-03-09T08:30:00.000Z");
    // Lord Howe skips half an hour, 02:00-02:30: 02:15 is 02:45.
    assert_eq!(to_db(&local_to_utc(&Australia::Lord_Howe, local("2025-10-05 02:15"))), "2025-10-04T15:45:00.000Z");
}

#[test]
fn a_skipped_midnight_starts_the_day_at_one() {
    // Chile skips Saturday 24:00 to Sunday 01:00.
    let day = NaiveDate::from_ymd_opt(2025, 9, 7).unwrap();
    assert_eq!(to_db(&local_midnight(&America::Santiago, day)), "2025-09-07T04:00:00.000Z");
}
