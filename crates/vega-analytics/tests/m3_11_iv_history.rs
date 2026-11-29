//! Plan unit M3-11: IV history, rank and percentile. Check numbers refer to
//! docs/PLAN.md.

use std::str::FromStr;

use chrono::{NaiveTime, TimeZone};
use vega_analytics::baseline::Rates;
use vega_analytics::iv_history::{
    BarRules, Excluded, FLAT_IV_HISTORY, LOOKBACK_DAYS, NO_IV_HISTORY, OptionBar, closing_chain,
    iv_standing, reconstructed_iv30,
};
use vega_domain::{Decimal, Expiry, NaiveDate, Price, Right, Timestamp};
use vega_quant::black::{self, Market};
use vega_testkit::strategies::{option, symbol};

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

// Check 1

#[test]
fn m3_11_rank_between_the_low_and_the_high_is_exact() {
    let history = [Some(0.60), Some(1.20), None, Some(1.60), Some(0.90)];
    let standing = iv_standing(&history, Some(1.04));
    let standing = standing.value().unwrap();
    assert_eq!(standing.rank, 0.44);
    assert_eq!((standing.low, standing.high), (0.60, 1.60));
    // Binary arithmetic would have missed by a unit in the last place.
    assert_ne!((1.04_f64 - 0.60) / (1.60 - 0.60), 0.44);
    // Today outside the history's range is the new low or high.
    assert_eq!(iv_standing(&history, Some(1.80)).value().unwrap().rank, 1.0);
    assert_eq!(iv_standing(&history, Some(0.50)).value().unwrap().rank, 0.0);
}

// Check 2

#[test]
fn m3_11_percentile_counts_days_strictly_below() {
    // 179 days below 1.04, 3 equal to it, 70 above: 252 in all.
    let mut history: Vec<Option<f64>> = Vec::new();
    for i in 0..179 {
        history.push(Some(0.60 + 0.002 * f64::from(i)));
    }
    history.extend([Some(1.04); 3]);
    for i in 0..70 {
        history.push(Some(1.10 + 0.005 * f64::from(i)));
    }
    // Interleave so order cannot matter.
    history.rotate_left(100);
    assert_eq!(history.len(), LOOKBACK_DAYS);
    let standing = *iv_standing(&history, Some(1.04)).value().unwrap();
    assert!(
        (standing.percentile - 0.710317).abs() <= 1e-6,
        "{}",
        standing.percentile
    );
    assert_eq!(standing.percentile, 179.0 / 252.0);
    assert_eq!(standing.lookback_days, 252);

    // Days older than the lookback are not counted.
    let mut longer = vec![Some(5.0); 40];
    longer.extend(history.iter().copied());
    assert_eq!(iv_standing(&longer, Some(1.04)).value().unwrap(), &standing);
}

// Check 3

#[test]
fn m3_11_a_short_history_uses_what_exists() {
    let history = [Some(0.80), None, Some(1.00), Some(1.20), Some(0.90), None];
    let standing = *iv_standing(&history, Some(1.05)).value().unwrap();
    assert_eq!(standing.lookback_days, 4);
    assert_eq!(standing.percentile, 0.75);
    assert_eq!(standing.rank, 0.625);

    assert_eq!(
        iv_standing(&[], Some(1.0))
            .reason()
            .map(|r| r.code().to_string()),
        Some(NO_IV_HISTORY.to_string())
    );
    assert_eq!(
        iv_standing(&[None, None], Some(1.0))
            .reason()
            .map(|r| r.code().to_string()),
        Some(NO_IV_HISTORY.to_string())
    );
    assert_eq!(
        iv_standing(&history, None)
            .reason()
            .map(|r| r.code().to_string()),
        Some(NO_IV_HISTORY.to_string())
    );
    assert_eq!(
        iv_standing(&[Some(1.0), Some(1.0)], Some(1.0))
            .reason()
            .map(|r| r.code().to_string()),
        Some(FLAT_IV_HISTORY.to_string())
    );
}

// Check 4

const RATE: f64 = 0.04;
const VOL: f64 = 0.45;

/// Bars for every strike from 80 to 120 on two expiries around 30 days,
/// priced at `VOL` with Black-Scholes and rounded to 1e-6, all traded 50
/// times with the last trade at 15:45.
fn synthetic_bars(day: NaiveDate, spot: f64) -> Vec<OptionBar> {
    let expiries = [
        Expiry::from_ymd(2026, 12, 11).unwrap(),
        Expiry::from_ymd(2027, 1, 15).unwrap(),
    ];
    let mut bars = Vec::new();
    for expiry in expiries {
        let years = expiry.days_from(day) as f64 / Expiry::DAYS_PER_YEAR;
        for k in 80..=120 {
            for right in [Right::Call, Right::Put] {
                let market = Market {
                    spot,
                    rate: RATE,
                    carry_yield: 0.0,
                };
                let value = black::price(right, &market, f64::from(k), VOL, years);
                let close = Decimal::try_from(value).unwrap().round_dp(6);
                bars.push(OptionBar {
                    contract: option("TEST", expiry, &k.to_string(), right),
                    close: Price::new(close).unwrap(),
                    volume: 50,
                    last_trade: new_york(day, 15, 45),
                });
            }
        }
    }
    bars
}

fn rates() -> Rates {
    Rates {
        rate: RATE,
        carry_yield: 0.0,
    }
}

#[test]
fn m3_11_synthetic_bars_at_a_known_vol_give_it_back() {
    let sessions = [
        ("2026-11-16", "100.00"),
        ("2026-11-17", "101.37"),
        ("2026-11-18", "98.62"),
        ("2026-11-19", "99.15"),
        ("2026-11-20", "103.40"),
    ];
    for (day, spot) in sessions {
        let day = date(day);
        let spot = Price::parse(spot).unwrap();
        let bars = synthetic_bars(day, spot.as_f64());
        let iv = reconstructed_iv30(
            symbol("TEST"),
            day,
            spot,
            &bars,
            &BarRules::default(),
            rates(),
        )
        .unwrap();
        let iv = *iv.value().expect("an IV from the bars");
        eprintln!("m3_11: {day} spot {spot}: IV30 {iv:.8}");
        assert!((iv - VOL).abs() <= 1e-4, "{day}: {iv}");
    }
}

// Check 5

#[test]
fn m3_11_thin_or_early_bars_are_excluded() {
    let day = date("2026-11-18");
    let bar = |volume: u64, last_trade: Timestamp, close: &str| OptionBar {
        contract: option(
            "TEST",
            Expiry::from_ymd(2026, 12, 18).unwrap(),
            "100",
            Right::Call,
        ),
        close: Price::parse(close).unwrap(),
        volume,
        last_trade,
    };
    let rules = BarRules::default();
    let table = [
        ("busy, late", bar(50, new_york(day, 15, 45), "2.50"), Ok(())),
        (
            "at the threshold",
            bar(10, new_york(day, 15, 0), "2.50"),
            Ok(()),
        ),
        (
            "one contract short",
            bar(9, new_york(day, 15, 45), "2.50"),
            Err(Excluded::ThinVolume),
        ),
        (
            "no volume",
            bar(0, new_york(day, 15, 45), "2.50"),
            Err(Excluded::ThinVolume),
        ),
        (
            "a minute early",
            bar(50, new_york(day, 14, 59), "2.50"),
            Err(Excluded::EarlyLastTrade),
        ),
        (
            "morning only",
            bar(500, new_york(day, 10, 30), "2.50"),
            Err(Excluded::EarlyLastTrade),
        ),
        (
            "the day before",
            bar(50, new_york(date("2026-11-17"), 15, 50), "2.50"),
            Err(Excluded::EarlyLastTrade),
        ),
        (
            "closed at zero",
            bar(50, new_york(day, 15, 45), "0"),
            Err(Excluded::NoPrice),
        ),
        (
            "thin and early",
            bar(1, new_york(day, 11, 0), "2.50"),
            Err(Excluded::ThinVolume),
        ),
    ];
    for (name, bar, want) in &table {
        assert_eq!(rules.check(bar, day), *want, "{name}");
    }

    // Excluded bars never reach the chain; the rest do, at their close.
    let bars: Vec<OptionBar> = table
        .iter()
        .enumerate()
        .map(|(i, (_, bar, _))| OptionBar {
            contract: option(
                "TEST",
                Expiry::from_ymd(2026, 12, 18).unwrap(),
                &(90 + i).to_string(),
                Right::Call,
            ),
            ..bar.clone()
        })
        .collect();
    let (chain, excluded) = closing_chain(
        symbol("TEST"),
        day,
        Price::parse("100").unwrap(),
        &bars,
        &rules,
    )
    .unwrap();
    let kept: usize = chain.slices().iter().map(|s| s.calls().len()).sum();
    assert_eq!(kept, 2);
    assert_eq!(excluded.len(), table.len() - 2);
    for (contract, why) in &excluded {
        let i = contract.strike.as_f64() as usize - 90;
        assert_eq!(Err(*why), table[i].2, "{}", table[i].0);
    }

    // With the ATM bars too thin, the next strikes that traded bracket the
    // forward instead, as on a live chain with gaps; the vol is flat, so it
    // is still recovered.
    let spot = Price::parse("100").unwrap();
    let mut thin = synthetic_bars(day, 100.0);
    for bar in &mut thin {
        let k = bar.contract.strike.as_f64();
        if (99.0..=101.0).contains(&k) {
            bar.volume = 2;
        }
    }
    let (chain, excluded) = closing_chain(symbol("TEST"), day, spot, &thin, &rules).unwrap();
    assert_eq!(excluded.len(), 2 * 3 * 2);
    assert!(chain.slices().iter().all(|s| {
        s.calls()
            .strikes()
            .all(|k| !(99.0..=101.0).contains(&k.as_f64()))
    }));
    let iv = reconstructed_iv30(symbol("TEST"), day, spot, &thin, &rules, rates()).unwrap();
    assert!((iv.value().unwrap() - VOL).abs() <= 1e-4);
    // With every bar too thin, the day has no IV rather than a stale one.
    for bar in &mut thin {
        bar.volume = 2;
    }
    let iv = reconstructed_iv30(symbol("TEST"), day, spot, &thin, &rules, rates()).unwrap();
    assert!(!iv.is_available());
}
