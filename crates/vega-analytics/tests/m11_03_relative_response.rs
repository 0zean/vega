//! Plan unit M11-03: the spot-vol response fitted in relative terms. Check
//! numbers refer to docs/PLAN.md. M5-02's own checks are
//! `m5_02_adjusted_delta.rs`.

use vega_analytics::adjusted_delta::{Scaling, SpotVol, adjusted_delta, fit, shrinkage};
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{GreeksByExpiry, MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{Money, NaiveDate, Strategy};
use vega_quant::rates::RateCurve;
use vega_testkit::strategies::f4;

/// A deterministic, uneven path for spot that ends at half where it began:
/// no randomness needed.
fn halving(days: usize) -> Vec<f64> {
    let last = (days - 1) as f64;
    (0..days)
        .map(|i| {
            let t = i as f64 / last;
            // The wobble is nothing at either end.
            40.0 * 0.5_f64.powf(t) * (1.0 + 0.04 * (i as f64 * 0.37).sin() * (4.0 * t * (1.0 - t)))
        })
        .collect()
}

/// Vols that answer each day's relative move in spot by `beta` times it.
fn responding(spots: &[f64], beta: f64) -> Vec<f64> {
    let mut vol = 1.2;
    let mut vols = vec![vol];
    for s in spots.windows(2) {
        vol += beta * (s[1] - s[0]) / s[0];
        vols.push(vol);
    }
    vols
}

/// The slope M5-02 fitted: the change in vol on the change in spot in
/// dollars, through the origin.
fn per_dollar_slope(spots: &[f64], vols: &[f64]) -> f64 {
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (s, v) in spots.windows(2).zip(vols.windows(2)) {
        let (ds, dv) = (s[1] - s[0], v[1] - v[0]);
        sxy += ds * dv;
        sxx += ds * ds;
    }
    sxy / sxx
}

// Check 1

#[test]
fn m11_03_a_noise_free_history_of_a_halving_spot_gives_back_beta() {
    let beta = 0.4682;
    let spots = halving(250);
    assert_eq!(spots[0], 40.0);
    assert!((spots[249] - 20.0).abs() <= 1e-12, "{}", spots[249]);
    let vols = responding(&spots, beta);
    assert!(vols.iter().all(|v| *v > 0.0));

    let got = fit(&spots, &vols).unwrap();
    assert!((got.raw - beta).abs() <= 1e-8, "{}", got.raw);
    assert_eq!(got.changes, 249);
    assert_eq!(got.beta, got.raw * shrinkage(249));

    // Per dollar today it is β over today's spot. The slope fitted per
    // dollar on the same history is the response at prices the underlying
    // has left behind.
    let today = spots[249];
    let truth = beta / today;
    assert!((got.raw / today - truth).abs() <= 1e-9);
    assert_eq!(got.per_dollar(today), got.beta / today);
    let old = per_dollar_slope(&spots, &vols);
    eprintln!(
        "m11_03: β/spot today {truth:.6} per $; fitted per dollar {old:.6}, {:.0}% away",
        100.0 * (old - truth).abs() / truth
    );
    assert!((old - truth).abs() > 0.30 * truth, "{old} vs {truth}");
}

// Check 2

const SPOT: f64 = 23.41;

/// Greeks by expiry today on F3's market, as M5-02 has them: flat 1.00
/// vols, r = 0.04, q = 0.
fn greeks_today(strategy: &Strategy) -> GreeksByExpiry {
    let today = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
    let rates = RateCurve::flat(0.04).unwrap();
    let vols = VolFn {
        today,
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
    profile.at(today).unwrap().greeks_at(SPOT)
}

#[test]
fn m11_03_beta_at_todays_spot_reproduces_the_m5_02_shares() {
    let beta = 0.4682;
    let greeks = greeks_today(&f4());
    let uniform = SpotVol::relative(beta, SPOT, Scaling::Uniform);
    assert!((uniform.per_dollar - 0.02).abs() <= 1e-12);
    let got = adjusted_delta(&greeks, &uniform).adjusted;
    assert!((got - 15.7016).abs() <= 1e-4, "{got}");
    let by_tenor = SpotVol::relative(beta, SPOT, Scaling::TenorScaled);
    let got = adjusted_delta(&greeks, &by_tenor).adjusted;
    assert!((got - 9.9884).abs() <= 1e-4, "{got}");
}

#[test]
fn m11_03_the_fitted_beta_is_the_dynamics_default_and_the_delta_response() {
    let spots = halving(250);
    let got = fit(&spots, &responding(&spots, 0.4682)).unwrap();
    // The same number, shrunk, drives the spot-vol beta dynamics …
    assert_eq!(got.dynamics().beta_30_days, got.beta);
    // … and the adjusted delta, per dollar at whatever spot is asked.
    let response = got.response(SPOT, Scaling::TenorScaled);
    assert_eq!(response.per_dollar, got.beta / SPOT);
    assert_eq!(response.scaling, Scaling::TenorScaled);
    // The two agree on a small move: β·ln(S / S₀) against c·(S − S₀).
    let moved = SPOT + 0.01;
    let by_dynamics = got.dynamics().beta(30.0) * (moved / SPOT).ln();
    let by_response = response.at(30) * (moved - SPOT);
    assert!(
        (by_dynamics - by_response).abs() <= 1e-7,
        "{by_dynamics} vs {by_response}"
    );
}

// Check 3

#[test]
fn m11_03_shrinkage_is_unchanged() {
    assert_eq!(shrinkage(60), 0.5);
    let spots = halving(61);
    let got = fit(&spots, &responding(&spots, 0.4682)).unwrap();
    assert_eq!(got.changes, 60);
    assert_eq!(got.weight, 0.5);
    assert_eq!(got.beta, got.raw / 2.0);
    assert!((got.beta - 0.2341).abs() <= 1e-8, "{}", got.beta);
}
