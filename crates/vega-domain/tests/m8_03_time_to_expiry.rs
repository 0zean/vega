//! Plan unit M8-03: time to expiry to the minute. Check numbers refer to
//! docs/PLAN.md. Checks 3 to 6 are in
//! `apps/desktop/src-tauri/tests/m8_03_expiry_day.rs` and, for the
//! fixtures, in M0-15's comparison of the committed payloads.

use std::str::FromStr;

use chrono::TimeZone;
use chrono_tz::America::New_York;
use vega_domain::{Expiry, NaiveDate, TimeDelta, Timestamp, days_to_close};

fn utc(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

/// `hour:minute` on New York's wall clock on `date`.
fn new_york(date: NaiveDate, hour: u32, minute: u32) -> Timestamp {
    New_York
        .from_local_datetime(&date.and_hms_opt(hour, minute, 0).unwrap())
        .single()
        .expect("an unambiguous New York time")
        .with_timezone(&chrono::Utc)
}

fn expiry(text: &str) -> Expiry {
    Expiry::new(NaiveDate::from_str(text).unwrap())
}

// Check 1

#[test]
fn m8_03_ten_in_the_morning_on_expiry_day_is_six_hours_of_a_year() {
    let dec18 = expiry("2026-12-18");
    // 10:00 in New York in December is 15:00 UTC.
    let at = utc("2026-12-18T15:00:00Z");
    assert_eq!(at, new_york(dec18.date(), 10, 0));
    assert_eq!(dec18.minutes_from(at), 360);
    assert!((dec18.years_from(at) - 6.0 / 8760.0).abs() <= 1e-15);
    assert!((days_to_close(at) - 0.25).abs() <= 1e-15);
    // Whole days are still what the calendar says: none.
    assert_eq!(dec18.days_from(dec18.date()), 0);
    assert_eq!(dec18.year_fraction(dec18.date()), 0.0);
}

// Check 2

#[test]
fn m8_03_from_the_close_n_days_before_expiry_is_exactly_n_over_365() {
    // 400 days back from mid-January 2027 crosses the clocks going back in
    // November 2026 and forward in March 2026.
    let jan15 = expiry("2027-01-15");
    let mut offsets = std::collections::BTreeSet::new();
    for n in 1..=400i64 {
        let date = jan15.date() - TimeDelta::days(n);
        let at = new_york(date, 16, 0);
        offsets.insert((at.naive_utc() - date.and_hms_opt(16, 0, 0).unwrap()).num_hours());
        let years = jan15.years_from(at);
        assert_eq!(
            years.to_bits(),
            (n as f64 / 365.0).to_bits(),
            "{n} days before, from {at}"
        );
        // And as whole days were measured before this unit.
        assert_eq!(years.to_bits(), jan15.year_fraction(date).to_bits());
        assert_eq!(days_to_close(at), 0.0);
    }
    // Both of New York's offsets from UTC were in the run: four hours in
    // summer, five in winter.
    assert_eq!(offsets.into_iter().collect::<Vec<_>>(), [4, 5]);
}

#[test]
fn m8_03_a_daylight_saving_change_adds_and_removes_nothing() {
    // The clocks go back on 1 November 2026: from 16:00 on Friday 30
    // October to 16:00 on Monday 2 November is 73 hours of elapsed time,
    // and three days on the wall clock.
    let nov2 = expiry("2026-11-02");
    let friday = new_york(NaiveDate::from_str("2026-10-30").unwrap(), 16, 0);
    let monday = new_york(nov2.date(), 16, 0);
    assert_eq!((monday - friday).num_hours(), 73);
    assert_eq!(nov2.minutes_from(friday), 3 * 1440);
    assert_eq!(
        nov2.years_from(friday).to_bits(),
        (3.0f64 / 365.0).to_bits()
    );
    // And forward on 8 March 2026: 71 hours, still three days.
    let mar9 = expiry("2026-03-09");
    let friday = new_york(NaiveDate::from_str("2026-03-06").unwrap(), 16, 0);
    assert_eq!((new_york(mar9.date(), 16, 0) - friday).num_hours(), 71);
    assert_eq!(mar9.minutes_from(friday), 3 * 1440);
}

#[test]
fn m8_03_time_is_counted_in_whole_minutes_and_runs_out_at_the_close() {
    let dec18 = expiry("2026-12-18");
    // Nine seconds before the close, as the live fixture chain is stamped,
    // is no minutes: it measures as the close does.
    let nearly = utc("2026-11-27T20:59:51Z");
    let close = utc("2026-11-27T21:00:00Z");
    assert_eq!(dec18.minutes_from(nearly), dec18.minutes_from(close));
    assert_eq!(
        dec18.years_from(nearly).to_bits(),
        (21.0f64 / 365.0).to_bits()
    );
    assert_eq!(days_to_close(nearly), 0.0);

    // On the day: alive until 16:00 New York, not after.
    let day = dec18.date();
    assert!(!dec18.has_passed(new_york(day, 15, 59)));
    assert_eq!(dec18.minutes_from(new_york(day, 15, 59)), 1);
    assert!(dec18.has_passed(new_york(day, 16, 0)));
    assert!(dec18.has_passed(new_york(day, 16, 1)));
    assert!(dec18.years_from(new_york(day, 18, 0)) < 0.0);
    // After the close the time to that day's own close is negative, and a
    // later expiry has that much less than whole days.
    let evening = new_york(day, 20, 0);
    assert!((days_to_close(evening) + 4.0 / 24.0).abs() <= 1e-15);
    let jan15 = expiry("2027-01-15");
    let days = jan15.days_from(day) as f64 + days_to_close(evening);
    assert!((jan15.years_from(evening) - days / 365.0).abs() <= 1e-15);
}
