//! Plan unit M8-01: the rate table. Check numbers refer to docs/PLAN.md;
//! the tooltip's side of check 3 is `apps/desktop/ui/tests/market.test.tsx`.

use std::str::FromStr;

use serde_json::Value;
use vega_analytics::multi_expiry::RateCurve;
use vega_desktop::codegen::{LIVE_F4_LEGS, f3_shell, fixture_request, live_request};
use vega_desktop::commands::{self, Shell};
use vega_desktop::payload;
use vega_desktop::rates::{self, RateTable, STALE_AFTER_DAYS, Source};
use vega_domain::{Environment, NaiveDate, Symbol, TimeDelta, Timestamp, market_date};

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

/// A table as you would keep it: dated, and sloped so tenors differ.
fn own_table(as_of: &str) -> RateTable {
    RateTable {
        as_of: day(as_of),
        curve: RateCurve::new([(30, 0.0431), (90, 0.0425), (365, 0.0402)]).unwrap(),
        source: Source::File,
    }
}

/// The assumptions of F4 analysed live on F3, on a shell given `table`.
fn live_assumptions(table: Option<RateTable>) -> Value {
    let shell = f3_shell(Environment::Paper, Vec::new());
    if let Some(table) = table {
        shell
            .attach_rates(table)
            .expect("no table was attached yet");
    }
    let bytes = block(commands::analyze(&shell, &live_request(LIVE_F4_LEGS))).unwrap();
    let (view, _): (Value, _) = payload::decode_message(&bytes).unwrap();
    view["assumptions"].clone()
}

// Check 1

#[test]
fn m8_01_the_committed_default_loads_and_reads_as_the_file_states() {
    let file: Value = serde_json::from_str(rates::DEFAULT).unwrap();
    let stated = |days: u64| {
        file["rates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["days"] == days)
            .unwrap_or_else(|| panic!("the default states no {days}-day rate"))["rate"]
            .as_f64()
            .unwrap()
    };
    let (as_of, curve) = rates::parse(rates::DEFAULT).unwrap();
    assert_eq!(as_of.to_string(), file["as_of"].as_str().unwrap());
    assert!((curve.rate(30.0) - stated(30)).abs() <= 1e-15);
    assert!((curve.rate(365.0) - stated(365)).abs() <= 1e-15);
    // Every tenor it states, and nothing between them invented oddly.
    assert_eq!(
        curve.points().len(),
        file["rates"].as_array().unwrap().len()
    );
    assert_eq!(RateTable::built_in("a test").curve, curve);
}

#[test]
fn m8_01_a_table_reads_linearly_between_its_tenors_and_flat_beyond_them() {
    let (_, curve) = rates::parse(
        r#"{ "as_of": "2026-12-01", "rates": [
            { "days": 90, "rate": 0.042 }, { "days": 30, "rate": 0.044 } ] }"#,
    )
    .unwrap();
    assert!((curve.rate(30.0) - 0.044).abs() <= 1e-15);
    assert!((curve.rate(60.0) - 0.043).abs() <= 1e-15);
    assert!((curve.rate(7.0) - 0.044).abs() <= 1e-15);
    assert!((curve.rate(400.0) - 0.042).abs() <= 1e-15);
}

// Check 2

#[test]
fn m8_01_a_missing_file_falls_back_to_the_built_in_table_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let table = RateTable::load(dir.path());
    assert!(table.assumed());
    assert_eq!(table.curve, RateTable::built_in("").curve);
    let Source::BuiltIn { why } = &table.source else {
        panic!("expected the built-in table");
    };
    assert!(why.contains("there is no"), "{why}");
    assert!(why.contains(rates::FILE), "{why}");
}

#[test]
fn m8_01_an_invalid_file_falls_back_to_the_built_in_table_naming_the_fault() {
    for (text, fault) in [
        ("not json", "is not a rate table"),
        (r#"{ "as_of": "2026-12-01", "rates": [] }"#, "empty"),
        // 4 written for 4%.
        (
            r#"{ "as_of": "2026-12-01", "rates": [{ "days": 30, "rate": 4.0 }] }"#,
            "not a rate as a fraction",
        ),
        (
            r#"{ "as_of": "2026-12-01", "rates": [
                { "days": 30, "rate": 0.04 }, { "days": 30, "rate": 0.05 } ] }"#,
            "more than once",
        ),
        (r#"{ "rates": [{ "days": 30, "rate": 0.04 }] }"#, "as_of"),
        (
            r#"{ "as_of": "December", "rates": [{ "days": 30, "rate": 0.04 }] }"#,
            "is not a rate table",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(rates::FILE), text).unwrap();
        let table = RateTable::load(dir.path());
        let Source::BuiltIn { why } = &table.source else {
            panic!("{text} was taken as a table");
        };
        assert!(why.contains(fault), "{text}: {why}");
        assert_eq!(table.curve, RateTable::built_in("").curve);
    }
}

#[test]
fn m8_01_your_own_file_is_used_and_not_marked() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(rates::FILE),
        r#"{ "as_of": "2026-11-20", "note": "Treasury bills",
             "rates": [{ "days": 30, "rate": 0.0431 }, { "days": 365, "rate": 0.0402 }] }"#,
    )
    .unwrap();
    let table = RateTable::load(dir.path());
    assert_eq!(table.source, Source::File);
    assert!(!table.assumed());
    assert_eq!(table.as_of, day("2026-11-20"));
    assert!((table.curve.rate(30.0) - 0.0431).abs() <= 1e-15);
}

#[test]
fn m8_01_the_assumptions_mark_the_rate_assumed_only_on_the_built_in_table() {
    // No table attached: the shell's own fallback.
    let assumed = live_assumptions(None);
    assert_eq!(assumed["rates"]["flags"], serde_json::json!(["assumed"]));
    assert!(assumed["rates"]["whyAssumed"].is_string());
    // A file that could not be used reaches the view with its reason.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(rates::FILE), "not json").unwrap();
    let broken = live_assumptions(Some(RateTable::load(dir.path())));
    assert_eq!(broken["rates"]["flags"], serde_json::json!(["assumed"]));
    assert!(
        broken["rates"]["whyAssumed"]
            .as_str()
            .unwrap()
            .contains("is not a rate table")
    );
    // Your own, recent table: nothing to mark.
    let own = live_assumptions(Some(own_table("2026-11-20")));
    assert_eq!(own["rates"]["flags"], serde_json::json!([]));
    assert_eq!(own["rates"]["whyAssumed"], Value::Null);
}

// Check 3

#[test]
fn m8_01_the_view_gives_the_rate_at_each_expirys_tenor_and_the_tables_date() {
    let table = own_table("2026-11-20");
    let view = live_assumptions(Some(table.clone()));
    assert_eq!(view["rates"]["asOf"], "2026-11-20");
    // F3 was read on 27 November: December 18 is 21 days on, January 15 is 49.
    let tenors = view["rates"]["tenors"].as_array().unwrap();
    let seen: Vec<(&str, u64, f64)> = tenors
        .iter()
        .map(|t| {
            (
                t["expiry"].as_str().unwrap(),
                t["days"].as_u64().unwrap(),
                t["rate"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("2026-12-18", 21, table.curve.rate(21.0)),
            ("2027-01-15", 49, table.curve.rate(49.0)),
        ]
    );
    // 21 days is before the first tenor, so flat at it; 49 is between two.
    assert!((seen[0].2 - 0.0431).abs() <= 1e-15);
    assert!(seen[1].2 < 0.0431 && seen[1].2 > 0.0425);
    // The analysis's own rate is the first expiry's.
    assert_eq!(view["rate"].as_f64().unwrap(), seen[0].2);
}

#[test]
fn m8_01_the_live_market_model_is_built_on_the_table() {
    let table = own_table("2026-11-20");
    let shell = f3_shell(Environment::Paper, Vec::new());
    shell.attach_rates(table.clone()).unwrap();
    let uvxy = Symbol::parse("UVXY").unwrap();
    let chain = shell.live().latest(&uvxy).unwrap();
    let model = shell.market_model(&uvxy, &chain).unwrap();
    assert_eq!(*model.rates(), table.curve);
    // Only the first table attached is kept.
    assert!(shell.attach_rates(own_table("2026-01-01")).is_err());
    assert_eq!(shell.rates().as_of, day("2026-11-20"));
}

#[test]
fn m8_01_a_fixture_analysis_carries_no_rate_table() {
    let shell = Shell::new(vega_desktop::codegen::StoppedClock(
        Timestamp::from_str("2026-11-27T21:00:00Z").unwrap(),
    ));
    let request = fixture_request("uvxy", "calendar_back_ratio");
    let bytes = block(commands::analyze(&shell, &request)).unwrap();
    let (view, _): (Value, _) = payload::decode_message(&bytes).unwrap();
    assert_eq!(view["assumptions"]["rates"], Value::Null);
}

// Check 4

#[test]
fn m8_01_a_table_more_than_ninety_days_old_is_flagged_stale() {
    assert_eq!(STALE_AFTER_DAYS, 90);
    let table = own_table("2026-08-01");
    let noon = |date: &str| Timestamp::from_str(&format!("{date}T17:00:00Z")).unwrap();
    // 30 October is 90 days on, 31 October 91.
    assert!(!table.stale(noon("2026-10-30")));
    assert!(table.stale(noon("2026-10-31")));
    assert_eq!(table.flags(noon("2026-10-30")), Vec::<String>::new());
    assert_eq!(table.flags(noon("2026-10-31")), ["stale_rates"]);
    // The day is New York's: 02:00 UTC on the 31st is still the 30th there.
    assert!(!table.stale(Timestamp::from_str("2026-10-31T02:00:00Z").unwrap()));
    assert_eq!(
        market_date(noon("2026-10-31") + TimeDelta::zero()),
        day("2026-10-31")
    );
    // A table dated after the clock is not stale.
    assert!(!table.stale(noon("2026-07-01")));
}

#[test]
fn m8_01_a_stale_table_is_flagged_on_the_analysis_and_still_used() {
    // The shell's clock reads 27 November: a table of 1 August is 118 days old.
    let table = own_table("2026-08-01");
    let view = live_assumptions(Some(table.clone()));
    assert_eq!(view["rates"]["flags"], serde_json::json!(["stale_rates"]));
    assert_eq!(view["rate"].as_f64().unwrap(), table.curve.rate(21.0));
    // Built-in and stale are both said.
    let mut old = RateTable::built_in("a test");
    old.as_of = day("2026-08-01");
    let view = live_assumptions(Some(old));
    assert_eq!(
        view["rates"]["flags"],
        serde_json::json!(["assumed", "stale_rates"])
    );
}
