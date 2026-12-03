//! Plan unit M5-02: adjusted delta. Check numbers refer to docs/PLAN.md;
//! the F4 anchors are in `fixtures/goldens/anchors.json`.

use std::str::FromStr;

use vega_analytics::adjusted_delta::{FitError, Scaling, SpotVol, adjusted_delta, fit, shrinkage};
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::history::DailyBars;
use vega_analytics::multi_expiry::{GreeksByExpiry, MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{Bar, Decimal, Money, NaiveDate, Price, Right, Split, Strategy, Symbol};
use vega_quant::black::{self, Market};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{dec_expiry, f4, leg};

const SPOT: f64 = 23.41;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

/// Greeks by expiry today on F3's market: flat 1.00 vols, r = 0.04, q = 0.
fn greeks_today(strategy: &Strategy) -> GreeksByExpiry {
    let rates = RateCurve::flat(0.04).unwrap();
    let vols = VolFn {
        today: today(),
        spot: SPOT,
        vol: |_: f64, _: f64| 1.00,
    };
    let market = SurfaceMarket {
        rates: &rates,
        carry: &CarryCurve::flat(0.0),
        vols: &vols,
        dynamics: &StickyStrike,
    };
    let profile = MultiExpiryProfile::new(strategy, Money::ZERO, market, BlackScholes).unwrap();
    profile.at(today()).unwrap().greeks_at(SPOT)
}

const UNIFORM: SpotVol = SpotVol {
    per_dollar: 0.02,
    scaling: Scaling::Uniform,
};

// Check 1

#[test]
fn m5_02_a_single_call_adds_vega_times_c() {
    let call = Strategy::new([leg("UVXY", dec_expiry(), "25", Right::Call, 1)]).unwrap();
    let deltas = adjusted_delta(&greeks_today(&call), &UNIFORM);
    // The same call straight from Black-Scholes: 21 days, r = 0.04.
    let market = Market {
        spot: SPOT,
        rate: 0.04,
        carry_yield: 0.0,
    };
    let g = black::greeks(Right::Call, &market, 25.0, 1.00, 21.0 / 365.0);
    let delta = 100.0 * g.delta;
    let vega = 100.0 * g.vega; // dollars per 1.00 of vol, for 100 shares
    assert!((deltas.black_scholes - delta).abs() <= 1e-12, "{deltas:?}");
    assert!(
        (deltas.adjusted - (delta + vega * 0.02)).abs() <= 1e-12,
        "{} vs {}",
        deltas.adjusted,
        delta + vega * 0.02
    );
    // Equities' negative response lowers a call's delta.
    let equity = SpotVol {
        per_dollar: -0.01,
        ..UNIFORM
    };
    assert!(adjusted_delta(&greeks_today(&call), &equity).adjusted < delta);
}

// Check 2

/// A deterministic, uneven walk for spot: no randomness needed.
fn walk(days: usize) -> Vec<f64> {
    (0..days)
        .map(|i| 20.0 + 3.0 * (i as f64 * 0.37).sin() + 0.05 * i as f64)
        .collect()
}

/// Vols that answer each day's relative move in spot by `beta` times it
/// (M11-03: the fit is on ΔS / S, not on ΔS).
fn responding(spots: &[f64], beta: f64) -> Vec<f64> {
    let mut vol = 0.9;
    let mut vols = vec![vol];
    for s in spots.windows(2) {
        vol += beta * (s[1] - s[0]) / s[0];
        vols.push(vol);
    }
    vols
}

#[test]
fn m5_02_a_noise_free_history_gives_back_c() {
    let c = 0.3;
    let spots = walk(250);
    let vols = responding(&spots, c);
    let got = fit(&spots, &vols).unwrap();
    assert!((got.raw - c).abs() <= 1e-8, "{}", got.raw);
    assert_eq!(got.changes, 249);
    assert_eq!(got.beta, got.raw * shrinkage(249));

    // Spot must be split adjusted: across a 1-for-10 reverse split the
    // as-traded close jumps tenfold with no vol response, and the slope
    // collapses; adjusted, it is recovered.
    let uvxy = Symbol::parse("UVXY").unwrap();
    let day = |i: usize| NaiveDate::from_ymd_opt(2024, 1, 1).unwrap() + chrono_days(i);
    let split_on = 120;
    let bars: Vec<Bar> = spots
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            // As traded: before the ex-date a share is a tenth of one after.
            let traded = if i < split_on { s / 10.0 } else { s };
            let p = Price::new(Decimal::from_str(&format!("{traded:.6}")).unwrap()).unwrap();
            Bar::new(day(i), p, p, p, p, Decimal::ONE).unwrap()
        })
        .collect();
    let as_traded = DailyBars::new(uvxy.clone(), bars).unwrap();
    let closes =
        |b: &DailyBars| -> Vec<f64> { b.bars().iter().map(|bar| bar.close.as_f64()).collect() };
    let unadjusted = fit(&closes(&as_traded), &vols).unwrap();
    assert!((unadjusted.raw - c).abs() > c / 2.0, "{}", unadjusted.raw);
    let split = Split::new(uvxy, day(split_on), Decimal::from(10), Decimal::ONE).unwrap();
    let adjusted = fit(&closes(&as_traded.adjusted(&[split])), &vols).unwrap();
    // The closes were rounded to six places, so the slope is only close.
    assert!((adjusted.raw - c).abs() <= 1e-4, "{}", adjusted.raw);

    assert_eq!(fit(&[20.0, 20.0], &[0.9, 0.95]), Err(FitError::NoMoves));
    assert_eq!(fit(&[20.0, 21.0], &[0.9]), Err(FitError::Mismatched));
}

fn chrono_days(i: usize) -> vega_domain::TimeDelta {
    vega_domain::TimeDelta::days(i as i64)
}

// Check 3

#[test]
fn m5_02_sixty_days_of_history_count_half() {
    assert_eq!(shrinkage(60), 0.5);
    assert_eq!(shrinkage(0), 0.0);
    assert!(shrinkage(240) > 0.79 && shrinkage(240) < 0.81);
    let spots = walk(61);
    let vols = responding(&spots, 0.2);
    let got = fit(&spots, &vols).unwrap();
    assert_eq!(got.weight, 0.5);
    assert_eq!(got.beta, got.raw / 2.0);
}

// Check 4

#[test]
fn m5_02_f4_adjusted_delta_uniform_and_by_tenor() {
    let greeks = greeks_today(&f4());
    let uniform = adjusted_delta(&greeks, &UNIFORM);
    assert!(
        (uniform.adjusted - 15.7016).abs() <= 1e-4,
        "{}",
        uniform.adjusted
    );
    let tenor = adjusted_delta(
        &greeks,
        &SpotVol {
            scaling: Scaling::TenorScaled,
            ..UNIFORM
        },
    );
    assert!(
        (tenor.adjusted - 9.9884).abs() <= 1e-4,
        "{}",
        tenor.adjusted
    );

    // Both against the anchors' Black-Scholes delta and vegas by expiry.
    let a = anchors();
    let g = |key: &str| a.number(&format!("f4.greeks_today.{key}"));
    let bs = g("delta_shares");
    assert!((uniform.black_scholes - bs).abs() <= 1e-4);
    let (dec, jan) = (
        g("vega_dollars_per_point_dec"),
        g("vega_dollars_per_point_jan"),
    );
    let by_tenor =
        bs + 100.0 * 0.02 * (dec * (30.0f64 / 21.0).sqrt() + jan * (30.0f64 / 49.0).sqrt());
    assert!((tenor.adjusted - by_tenor).abs() <= 1e-4, "{by_tenor}");
}
