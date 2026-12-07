//! Plan unit M10-07: what the probe recorded on 2026-12-06, against the
//! mappings M10-02 and M8-04 wrote from Alpaca's documentation. Check
//! numbers refer to docs/PLAN.md.
//!
//! The files under `fixtures/alpaca/recorded/history_UVXY_*` are UVXY's
//! daily bars for 2024 from the IEX feed, asked for as traded and again
//! without an adjustment, its splits in that year, and its asset record.
//! `cargo run -p vega-alpaca --example record_history` records them afresh.

use std::str::FromStr;

use serde_json::Value;
use vega_alpaca::history_probe::{DefaultAdjustment, compare};
use vega_alpaca::mapping::{asset, corporate_action_splits, daily_bars_page};
use vega_app::history::price_history;
use vega_domain::{Bar, Decimal, NaiveDate, Split, Stat, Symbol};

const RAW: &str = include_str!("../../../fixtures/alpaca/recorded/history_UVXY_bars_raw_1.json");
const UNASKED: &str =
    include_str!("../../../fixtures/alpaca/recorded/history_UVXY_bars_unasked_1.json");
const ACTIONS: &str =
    include_str!("../../../fixtures/alpaca/recorded/history_UVXY_corporate_actions_1.json");
const ASSET: &str = include_str!("../../../fixtures/alpaca/recorded/history_UVXY_asset.json");
const SUMMARY: &str = include_str!("../../../fixtures/alpaca/recorded/history_UVXY_summary.json");

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn bars(page: &str) -> Vec<Bar> {
    let page = daily_bars_page(page).unwrap();
    assert_eq!(page.report.skipped, 0);
    assert_eq!(page.next_page_token.filter(|t| !t.is_empty()), None);
    page.items
}

fn splits() -> Vec<Split> {
    corporate_action_splits(ACTIONS).unwrap().items
}

// Check 1

#[test]
fn m10_07_recorded_bars_map_to_one_bar_per_trading_day_of_2024() {
    let bars = bars(RAW);
    // 2024 had 252 trading days.
    assert_eq!(bars.len(), 252);
    assert_eq!(bars[0].date, day("2024-01-02"));
    assert_eq!(bars[251].date, day("2024-12-31"));
    assert!(bars.windows(2).all(|w| w[0].date < w[1].date));

    // A bar is stamped midnight in New York: 05:00 UTC in winter and
    // 04:00 in summer. Either way the mapper's day is the stamp's own
    // date, and it is never a weekend.
    let sent: Value = serde_json::from_str(RAW).unwrap();
    let stamps: Vec<&str> = sent["bars"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["t"].as_str().unwrap())
        .collect();
    for (bar, stamp) in bars.iter().zip(&stamps) {
        assert_eq!(bar.date.to_string(), stamp[..10]);
        assert!(bar.date.format("%u").to_string().parse::<u32>().unwrap() <= 5);
    }
    let hours = |date: &str| {
        let stamp = stamps.iter().find(|s| s.starts_with(date)).unwrap();
        stamp[10..].to_string()
    };
    // Either side of both clock changes.
    assert_eq!(hours("2024-03-08"), "T05:00:00Z");
    assert_eq!(hours("2024-03-11"), "T04:00:00Z");
    assert_eq!(hours("2024-11-01"), "T04:00:00Z");
    assert_eq!(hours("2024-11-04"), "T05:00:00Z");

    // Every field of one bar, as sent.
    let first = bars[0];
    let dec = |text: &str| Decimal::from_str(text).unwrap();
    assert_eq!(
        (
            first.open.value(),
            first.high.value(),
            first.low.value(),
            first.close.value(),
            first.volume
        ),
        (
            dec("8.7"),
            dec("8.97"),
            dec("8.34"),
            dec("8.42"),
            dec("243658")
        )
    );
}

#[test]
fn m10_07_recorded_corporate_actions_map_to_the_reverse_split_the_bars_show() {
    let splits = splits();
    let expected = Split::new(uvxy(), day("2024-04-11"), 5.into(), 1.into()).unwrap();
    assert_eq!(splits, [expected]);

    // As traded, the price steps up about five times on the ex-date and
    // on no other day: the ex-date is the first day on the new basis.
    let bars = bars(RAW);
    let jumps: Vec<NaiveDate> = bars
        .windows(2)
        .filter(|w| w[1].close.value() > w[0].close.value() * Decimal::from(2))
        .map(|w| w[1].date)
        .collect();
    assert_eq!(jumps, [day("2024-04-11")]);
    let at = bars
        .iter()
        .position(|b| b.date == day("2024-04-11"))
        .unwrap();
    let ratio = bars[at].close.as_f64() / bars[at - 1].close.as_f64();
    assert!((ratio / 5.0 - 1.0).abs() < 0.1, "{ratio}");
}

#[test]
fn m10_07_recorded_bars_adjusted_for_the_recorded_split_have_no_jump() {
    // M10-02's own path: bars as traded, the splits applied once.
    let Stat::Value(history) = price_history(&uvxy(), bars(RAW), &splits()) else {
        panic!("the recorded year is a usable history");
    };
    assert_eq!(history.closes.len(), 252);
    // Before the split, five times the price as traded; from it, as sent.
    assert!((history.closes[0] - 8.42 * 5.0).abs() < 1e-9);
    assert!((history.closes[251] - 20.7).abs() < 1e-9);
    let at = history
        .dates
        .iter()
        .position(|d| *d == day("2024-04-11"))
        .unwrap();
    assert!((history.closes[at - 1] - 34.5).abs() < 1e-9);
    assert!((history.closes[at] - 33.36).abs() < 1e-9);
    // The split leaves an ordinary day's return behind, where unadjusted
    // it would be ln 5.
    assert!(history.returns[at - 1].abs() < 0.05);
    // UVXY's largest one-day move of 2024 was 5 August; nothing else in
    // the year is near the size of a split.
    let largest = history.returns.iter().fold(0.0_f64, |m, r| m.max(r.abs()));
    assert!(largest < 0.6, "{largest}");
}

#[test]
fn m10_07_recorded_asset_maps_and_is_not_borrowable() {
    let record = asset(ASSET, &uvxy()).unwrap();
    // Both flags are booleans, as M8-04 reads them. On the day recorded
    // UVXY could not be sold short at all.
    assert!(!record.shortable);
    assert!(!record.easy_to_borrow);
    assert!(!record.borrowable());
    // The flags agree with the member M8-04 does not read.
    let sent: Value = serde_json::from_str(ASSET).unwrap();
    assert_eq!(sent["borrow_status"], "hard_to_borrow");
    assert_eq!(sent["symbol"], "UVXY");
}

// Check 2

#[test]
fn m10_07_recorded_bars_without_an_adjustment_parameter_are_as_traded() {
    // Alpaca's default is `raw`: the two replies are the same text.
    assert_eq!(RAW, UNASKED);
    let comparison = compare(&bars(RAW), &bars(UNASKED), &splits());
    assert_eq!(comparison.verdict, DefaultAdjustment::Raw);
    // 2 January to 10 April: the days before the split.
    assert_eq!(comparison.days, 69);
    assert_eq!(comparison.as_raw, 69);
}

#[test]
fn m10_07_recorded_summary_matches_the_pages() {
    let summary: Value = serde_json::from_str(SUMMARY).unwrap();
    assert_eq!(summary["symbol"], "UVXY");
    assert_eq!(summary["errors"], serde_json::json!([]));
    assert_eq!(summary["raw_bars"], bars(RAW).len());
    assert_eq!(summary["unasked_bars"], bars(UNASKED).len());
    assert_eq!(summary["bars_without_adjustment_parameter"], "raw");
    assert_eq!(summary["days_before_a_split_compared"], 69);
    assert_eq!(summary["splits"].as_array().unwrap().len(), splits().len());
    assert_eq!(summary["splits"][0]["ex_date"], "2024-04-11");
    assert_eq!(summary["asset"]["shortable"], false);
    assert_eq!(summary["asset"]["easy_to_borrow"], false);
}
