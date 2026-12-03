//! Plan unit M10-04, as plain functions: when activities are read, and
//! when the expiry-day warnings stand. Check numbers refer to
//! docs/PLAN.md; the checks on a shell with a journal are
//! `apps/desktop/src-tauri/tests/m10_04_activities.rs`.

use std::str::FromStr;

use vega_app::prompts::ExpiryDayWarning::{
    ExerciseInstructionsClosed, LiquidationStarted, OpeningStopped,
};
use vega_app::prompts::{ExpiryDayWarning, expiry_day_warnings};
use vega_app::reconcile::poll_due;
use vega_domain::{Expiry, NaiveDate, Timestamp};

fn utc(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

// Check 1

#[test]
fn m10_04_a_read_is_due_once_a_weekdays_open_or_an_expiry_days_2115_has_passed() {
    // Friday 18 December 2026; winter, so New York is UTC − 5.
    let expiries = [day("2026-12-18")];
    let table: &[(&str, &str, bool, &str)] = &[
        (
            "2026-12-18T05:00:00Z",
            "2026-12-18T14:29:59Z",
            false,
            "before the open",
        ),
        (
            "2026-12-18T05:00:00Z",
            "2026-12-18T14:30:00Z",
            true,
            "the open",
        ),
        (
            "2026-12-18T14:30:00Z",
            "2026-12-18T14:30:00Z",
            false,
            "read at the open",
        ),
        (
            "2026-12-18T14:30:00Z",
            "2026-12-19T02:14:59Z",
            false,
            "all day after it",
        ),
        (
            "2026-12-18T14:30:00Z",
            "2026-12-19T02:15:00Z",
            true,
            "21:15 on the expiry",
        ),
        (
            "2026-12-19T02:15:00Z",
            "2026-12-21T14:29:59Z",
            false,
            "the weekend",
        ),
        (
            "2026-12-19T02:15:00Z",
            "2026-12-21T14:30:00Z",
            true,
            "Monday's open",
        ),
        (
            "2026-12-21T14:30:00Z",
            "2026-12-22T05:00:00Z",
            false,
            "Monday: no expiry",
        ),
        (
            "2026-12-18T14:31:00Z",
            "2026-12-18T14:30:00Z",
            false,
            "the clock gone back",
        ),
        (
            "2026-11-01T00:00:00Z",
            "2026-12-19T15:00:00Z",
            true,
            "weeks away",
        ),
    ];
    for &(last, now, due, what) in table {
        assert_eq!(poll_due(utc(last), utc(now), &expiries), due, "{what}");
    }
}

#[test]
fn m10_04_the_times_are_new_yorks_in_summer_as_in_winter() {
    // Friday 19 June 2026: New York is UTC − 4, so the open is 13:30 UTC
    // and 21:15 is 01:15 UTC the next day.
    let expiries = [day("2026-06-19")];
    let midnight = utc("2026-06-19T04:00:00Z");
    assert!(!poll_due(midnight, utc("2026-06-19T13:29:59Z"), &expiries));
    assert!(poll_due(midnight, utc("2026-06-19T13:30:00Z"), &expiries));
    let opened = utc("2026-06-19T13:30:00Z");
    assert!(!poll_due(opened, utc("2026-06-20T01:14:59Z"), &expiries));
    assert!(poll_due(opened, utc("2026-06-20T01:15:00Z"), &expiries));
    // With nothing expiring that day, the evening has no read.
    assert!(!poll_due(opened, utc("2026-06-20T03:59:00Z"), &[]));
}

// Check 4

#[test]
fn m10_04_each_warning_stands_from_its_time_on_the_expiry_day() {
    let expiring = [
        Expiry::from_ymd(2026, 12, 18).unwrap(),
        Expiry::from_ymd(2027, 1, 15).unwrap(),
    ];
    let all = [
        ExerciseInstructionsClosed,
        OpeningStopped,
        LiquidationStarted,
    ];
    let table: &[(&str, &[ExpiryDayWarning])] = &[
        ("2026-12-18T14:30:00Z", &[]),
        ("2026-12-18T19:59:59Z", &[]),
        ("2026-12-18T20:00:00Z", &all[..1]),
        ("2026-12-18T20:14:59Z", &all[..1]),
        ("2026-12-18T20:15:00Z", &all[..2]),
        ("2026-12-18T20:29:59Z", &all[..2]),
        ("2026-12-18T20:30:00Z", &all),
        ("2026-12-18T21:00:00Z", &all),
        // The evening is still that day in New York.
        ("2026-12-19T04:59:00Z", &all),
        // The day before and the day after, at 15:30.
        ("2026-12-17T20:30:00Z", &[]),
        ("2026-12-19T20:30:00Z", &[]),
        // The January expiry's own afternoon.
        ("2027-01-15T20:15:00Z", &all[..2]),
    ];
    for &(now, expected) in table {
        assert_eq!(expiry_day_warnings(utc(now), expiring), expected, "{now}");
    }
    // Nothing expiring: no warning at any hour.
    assert!(expiry_day_warnings(utc("2026-12-18T20:30:00Z"), []).is_empty());
    // In summer 15:00 New York is 19:00 UTC.
    let june = [Expiry::from_ymd(2026, 6, 19).unwrap()];
    assert!(expiry_day_warnings(utc("2026-06-19T18:59:59Z"), june).is_empty());
    assert_eq!(
        expiry_day_warnings(utc("2026-06-19T19:00:00Z"), june),
        [ExerciseInstructionsClosed]
    );
}
