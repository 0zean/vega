//! Plan unit M6-03: the bar-reconstructed source. Check numbers refer to
//! docs/PLAN.md.
//!
//! Option bars are synthetic, as in M3-11 check 4: Black-Scholes closes
//! at a known vol for strikes 80 to 120 on two expiries around 30 days,
//! rounded to 1e-6, each traded 50 times with the last trade at 15:45.

use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::{NaiveTime, TimeZone};
use vega_analytics::backtest::{Config, ExitPlan, Fidelity, Managed};
use vega_analytics::baseline::Rates;
use vega_analytics::history::DailyBars;
use vega_analytics::iv_history::{BarRules, OptionBar};
use vega_analytics::reconstructed::{
    BarHistory, MISSING_BARS, NO_USABLE_BARS, ReconstructedDay, TRADE_BASED_SPREAD,
};
use vega_domain::{
    Bar, ChainSnapshot, Decimal, Expiry, NaiveDate, Price, Right, Strategy, Timestamp,
};
use vega_quant::black::{self, Market};
use vega_testkit::strategies::{leg, option, symbol};

const RATE: f64 = 0.04;

fn date(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn new_york(day: NaiveDate, hour: u32, minute: u32) -> Timestamp {
    chrono_tz::America::New_York
        .from_local_datetime(&day.and_time(NaiveTime::from_hms_opt(hour, minute, 0).unwrap()))
        .single()
        .unwrap()
        .to_utc()
}

fn dec_11() -> Expiry {
    Expiry::from_ymd(2026, 12, 11).unwrap()
}

/// Bars for strikes 80 to 120 on Dec 11 and Jan 15, at `vol`, each traded
/// `volume` times with the last trade at 15:45.
fn option_bars(day: NaiveDate, spot: f64, vol: f64, volume: u64) -> Vec<OptionBar> {
    let mut bars = Vec::new();
    for expiry in [dec_11(), Expiry::from_ymd(2027, 1, 15).unwrap()] {
        let years = expiry.days_from(day) as f64 / Expiry::DAYS_PER_YEAR;
        for k in 80..=120 {
            for right in [Right::Call, Right::Put] {
                let market = Market {
                    spot,
                    rate: RATE,
                    carry_yield: 0.0,
                };
                let value = black::price(right, &market, f64::from(k), vol, years);
                bars.push(OptionBar {
                    contract: option("TEST", expiry, &k.to_string(), right),
                    close: Price::new(Decimal::try_from(value).unwrap().round_dp(6)).unwrap(),
                    volume,
                    last_trade: new_york(day, 15, 45),
                });
            }
        }
    }
    bars
}

/// Sessions as (date, underlying close, vol of the day's option bars).
fn sessions() -> Vec<(&'static str, &'static str, f64)> {
    vec![
        ("2026-11-09", "100.00", 0.40),
        ("2026-11-10", "101.37", 0.45),
        ("2026-11-11", "98.62", 0.55),
        ("2026-11-12", "99.15", 0.50),
        ("2026-11-13", "103.40", 0.35),
        ("2026-11-16", "102.10", 0.38),
        ("2026-11-17", "100.80", 0.42),
        ("2026-11-18", "97.90", 0.60),
    ]
}

fn underlying(rows: &[(&str, &str, f64)]) -> DailyBars {
    let bars = rows
        .iter()
        .map(|(day, close, _)| {
            let p = Price::parse(close).unwrap();
            Bar::new(date(day), p, p, p, p, Decimal::from(1_000_000)).unwrap()
        })
        .collect();
    DailyBars::new(symbol("TEST"), bars).unwrap()
}

/// Every session's option bars at its vol.
fn all_bars(rows: &[(&str, &str, f64)]) -> BTreeMap<NaiveDate, Vec<OptionBar>> {
    rows.iter()
        .map(|(day, close, vol)| {
            let spot = Price::parse(close).unwrap().as_f64();
            (date(day), option_bars(date(day), spot, *vol, 50))
        })
        .collect()
}

fn rates() -> Rates {
    Rates {
        rate: RATE,
        carry_yield: 0.0,
    }
}

// Check 1

#[test]
fn m6_03_synthetic_option_bars_give_back_the_iv_series() {
    let rows = sessions();
    let (stock, options) = (underlying(&rows), all_bars(&rows));
    let history = BarHistory::new(&stock, &options, BarRules::default(), rates());

    let series = history.iv_series();
    assert_eq!(series.len(), rows.len());
    for ((day, iv), (expected_day, _, vol)) in series.iter().zip(&rows) {
        assert_eq!(*day, date(expected_day));
        let iv = iv.unwrap_or_else(|| panic!("{day}: no IV"));
        eprintln!("m6_03: {day}: vol {vol}, recovered {iv:.8}");
        assert!((iv - vol).abs() <= 1e-4, "{day}: {iv} against {vol}");
    }
    // Every bar was used.
    for day in history.days() {
        let day = day.unwrap();
        assert_eq!((day.used, day.excluded), (164, 0));
    }
}

// Check 2

#[test]
fn m6_03_days_with_missing_bars_are_skipped_and_counted() {
    let rows = sessions();
    let stock = underlying(&rows);
    let mut options = all_bars(&rows);
    // Nov 11: no entry at all. Nov 13: an empty list. Nov 17: every bar
    // too thin. Nov 16: the Dec 11 calls thin, the rest fine.
    options.remove(&date("2026-11-11"));
    options.insert(date("2026-11-13"), Vec::new());
    options.insert(
        date("2026-11-17"),
        option_bars(date("2026-11-17"), 100.80, 0.42, 5),
    );
    for bar in options.get_mut(&date("2026-11-16")).unwrap() {
        if bar.contract.expiry == dec_11() && bar.contract.right == Right::Call {
            bar.volume = 3;
        }
    }
    let history = BarHistory::new(&stock, &options, BarRules::default(), rates());

    let skipped: Vec<(NaiveDate, String)> = history
        .days()
        .filter_map(Result::err)
        .map(|s| (s.date, s.reason.code().to_string()))
        .collect();
    assert_eq!(
        skipped,
        [
            (date("2026-11-11"), MISSING_BARS.to_string()),
            (date("2026-11-13"), MISSING_BARS.to_string()),
            (date("2026-11-17"), NO_USABLE_BARS.to_string()),
        ]
    );

    // The series keeps every session, with no IV on a skipped one.
    let series = history.iv_series();
    let missing: Vec<NaiveDate> = series
        .iter()
        .filter(|(_, iv)| iv.is_none())
        .map(|(d, _)| *d)
        .collect();
    assert_eq!(missing, skipped.iter().map(|(d, _)| *d).collect::<Vec<_>>());

    // A partly thin session is used, with the thin bars counted.
    let partial: ReconstructedDay = history.day(5).unwrap();
    assert_eq!(partial.date, date("2026-11-16"));
    assert_eq!((partial.used, partial.excluded), (123, 41));
    assert!((partial.iv30.value().unwrap() - 0.38).abs() <= 1e-4);

    // A backtest sees only the sessions with a chain, and lists the rest.
    let never = Managed {
        entry: |_: &ChainSnapshot| None,
        exits: ExitPlan::default(),
    };
    let report = history
        .backtest(&never, &Config::default(), TRADE_BASED_SPREAD)
        .unwrap();
    assert_eq!(report.skipped.len(), 3);
    assert_eq!(report.backtest.decisions.len(), rows.len() - 3);
    let traded_days: Vec<NaiveDate> = report
        .backtest
        .decisions
        .iter()
        .map(|d| vega_domain::market_date(d.as_of))
        .collect();
    for (day, _) in &skipped {
        assert!(!traded_days.contains(day), "{day}");
    }
}

// Check 3

/// Buys the 100 call on Dec 11 on the first session, and holds.
fn long_call(snapshot: &ChainSnapshot) -> Option<Strategy> {
    (vega_domain::market_date(snapshot.as_of()) == date("2026-11-09"))
        .then(|| Strategy::new([leg("TEST", dec_11(), "100", Right::Call, 1)]).unwrap())
}

#[test]
fn m6_03_every_result_is_labelled_trade_based() {
    let rows = sessions();
    let stock = underlying(&rows);
    let mut options = all_bars(&rows);
    options.remove(&date("2026-11-12"));
    let history = BarHistory::new(&stock, &options, BarRules::default(), rates());

    for day in history.days().filter_map(Result::ok) {
        assert_eq!(day.fidelity, Fidelity::TradeBased);
        let json = serde_json::to_string(&day).unwrap();
        assert!(json.contains(r#""fidelity":"trade_based""#), "{json}");
    }
    let managed = Managed {
        entry: long_call,
        exits: ExitPlan::half_profit_or_21_dte(),
    };
    let never = Managed {
        entry: |_: &ChainSnapshot| None,
        exits: ExitPlan::default(),
    };
    for report in [
        history
            .backtest(&managed, &Config::default(), TRADE_BASED_SPREAD)
            .unwrap(),
        history
            .backtest(&never, &Config::default(), TRADE_BASED_SPREAD)
            .unwrap(),
    ] {
        assert_eq!(report.fidelity, Fidelity::TradeBased);
        assert_eq!(report.backtest.fidelity, Fidelity::TradeBased);
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(json.matches(r#""fidelity":"trade_based""#).count(), 2);
        assert!(!json.contains(r#""fidelity":"quoted""#));
        assert!(!json.contains(r#""fidelity":"synthetic""#));
    }

    // No sessions at all is still a trade-based result.
    let empty = BTreeMap::new();
    let report = BarHistory::new(&stock, &empty, BarRules::default(), rates())
        .backtest(&managed, &Config::default(), TRADE_BASED_SPREAD)
        .unwrap();
    assert_eq!(report.fidelity, Fidelity::TradeBased);
    assert_eq!(report.backtest.fidelity, Fidelity::TradeBased);
    assert_eq!(report.skipped.len(), rows.len());
}

#[test]
fn m6_03_backtests_trade_on_a_wide_spread_around_each_close() {
    let rows = sessions();
    let (stock, options) = (underlying(&rows), all_bars(&rows));
    let history = BarHistory::new(&stock, &options, BarRules::default(), rates());
    let hold = Managed {
        entry: long_call,
        exits: ExitPlan::default(),
    };
    let report = history
        .backtest(&hold, &Config::default(), TRADE_BASED_SPREAD)
        .unwrap();
    let close = |day: &str| {
        options[&date(day)]
            .iter()
            .find(|b| b.contract == option("TEST", dec_11(), "100", Right::Call))
            .unwrap()
            .close
            .value()
    };
    // Bought at the close plus max(0.05, 5%); valued on the last session
    // at that close less the same.
    let widen = |c: Decimal| Decimal::new(5, 2).max(c * Decimal::new(5, 2));
    let first = close("2026-11-09");
    let trade = &report.backtest.trades[0];
    assert_eq!(
        trade.legs[0].entry.value(),
        (first + widen(first)).round_dp(6)
    );
    let last = close("2026-11-18");
    let sell = (last - widen(last)).round_dp(6);
    assert_eq!(
        trade.open_pnl.as_ref().unwrap().value().unwrap().amount(),
        (sell - trade.legs[0].entry.value()) * Decimal::ONE_HUNDRED
    );
}
