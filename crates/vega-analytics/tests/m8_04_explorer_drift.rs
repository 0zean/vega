//! Plan unit M8-04, check 4: the explorer's terminal prices drift at the
//! rate less the carry. Check numbers refer to docs/PLAN.md; the rest of
//! the unit is `apps/desktop/src-tauri/tests/m8_04_hedge_model.rs`.

use vega_analytics::adjustments::RiskModel;
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::SurfaceMarket;
use vega_domain::NaiveDate;
use vega_quant::rates::RateCurve;
use vega_testkit::strategies::dec_expiry;

const SPOT: f64 = 23.41;
const RATE: f64 = 0.04;
const VOL: f64 = 1.00;
const YEARS: f64 = 21.0 / 365.0;
const PATHS: usize = 4000;

/// The terminal prices of a model drifting at `RATE − carry_yield`.
fn terminals(carry_yield: f64, seed: u64) -> Vec<f64> {
    let rates = RateCurve::flat(RATE).unwrap();
    let carry = CarryCurve::flat(carry_yield);
    let vols = VolFn {
        today: NaiveDate::from_ymd_opt(2026, 11, 27).unwrap(),
        spot: SPOT,
        vol: |_: f64, _: f64| VOL,
    };
    RiskModel {
        market: SurfaceMarket {
            rates: &rates,
            carry: &carry,
            vols: &vols,
            dynamics: &StickyStrike,
        },
        horizon: dec_expiry().date(),
        vol: VOL,
        rate: RATE,
        carry_yield,
        years: YEARS,
        seed,
        paths: PATHS,
        level: 0.95,
    }
    .terminals()
}

fn mean_and_standard_error(prices: &[f64]) -> (f64, f64) {
    let n = prices.len() as f64;
    let mean = prices.iter().sum::<f64>() / n;
    let variance = prices.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, (variance / n).sqrt())
}

// Check 4

#[test]
fn m8_04_with_a_thirty_percent_borrow_cost_the_terminal_mean_is_the_forward() {
    let forward = SPOT * ((RATE - 0.30) * YEARS).exp();
    let no_carry = SPOT * (RATE * YEARS).exp();
    for seed in [20261130, 1, 7] {
        let prices = terminals(0.30, seed);
        assert_eq!(prices.len(), PATHS);
        let (mean, se) = mean_and_standard_error(&prices);
        assert!(
            (mean - forward).abs() <= 4.0 * se,
            "seed {seed}: mean {mean} against the forward {forward}, standard error {se}"
        );
        // The same normals without the carry sit a fixed ratio higher: the
        // drift is the only thing that moved.
        let before = terminals(0.0, seed);
        for (with, without) in prices.iter().zip(&before) {
            assert!((with / without - (-0.30 * YEARS).exp()).abs() <= 1e-12);
        }
        let (mean, se) = mean_and_standard_error(&before);
        assert!((mean - no_carry).abs() <= 4.0 * se);
    }
    // The two forwards are far enough apart to tell: 1.7% of spot.
    assert!(no_carry - forward > 0.39);
}

#[test]
fn m8_04_with_no_carry_the_terminals_are_what_they_were() {
    // An offline fixture states no carry: its explorer is unchanged.
    let prices = terminals(0.0, 20261130);
    let drift = (RATE - 0.5 * VOL * VOL) * YEARS;
    assert!(prices.iter().all(|p| p.is_finite() && *p > 0.0));
    let median_like = SPOT * drift.exp();
    let below = prices.iter().filter(|p| **p < median_like).count();
    // About half below the median, as a lognormal has.
    assert!((1850..=2150).contains(&below), "{below}");
}
