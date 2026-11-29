//! Plan unit M3-10: terminal-matched path weights. Check numbers refer to
//! docs/PLAN.md.
//!
//! The base is 200,000 GBM paths on F1's market (spot 100, no drift, vol
//! 0.20, 30 days) with their own lognormal as base density. Targets are a
//! shifted lognormal and L1 on a skewed eSSVI slice.

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::implied::MarketImplied;
use vega_analytics::market::{ExpiryQuotes, SliceQuotes, VolQuote, VolSurface};
use vega_analytics::weights::{PathWeights, WeightError};
use vega_quant::essvi::Essvi;
use vega_quant::paths::{Gbm, PathSpec, simulate};
use vega_testkit::strategies::dec_expiry;

const SPOT: f64 = 100.0;
const YEARS: f64 = 30.0 / 365.0;
const PATHS: usize = 200_000;
const PROBABILITIES: [f64; 5] = [0.05, 0.25, 0.50, 0.75, 0.95];

fn terminal(paths: usize, seed: u64) -> Vec<f64> {
    let spec = PathSpec {
        paths,
        steps: 1,
        years: YEARS,
        seed,
        antithetic: false,
    };
    let gbm = Gbm {
        spot: SPOT,
        drift: 0.0,
        vol: 0.20,
    };
    simulate(&gbm, &spec, 8).unwrap().terminal().collect()
}

fn base() -> Lognormal {
    Lognormal::new(SPOT, 0.20, YEARS).unwrap()
}

/// L1 on one 30-day slice with negative skew, fitted to spread-free quotes
/// (as M3-03's checks).
fn skewed_surface() -> VolSurface {
    let params = Essvi {
        theta: 0.20 * 0.20 * YEARS,
        rho: -0.5,
        psi: 0.06,
    };
    let quotes = (0..=24)
        .map(|i| {
            let k = -0.3 + 0.6 * f64::from(i) / 24.0;
            let vol = params.vol(k, YEARS);
            VolQuote {
                log_moneyness: k,
                bid: vol,
                ask: vol,
                mid: vol,
            }
        })
        .collect();
    VolSurface::build(&[ExpiryQuotes {
        expiry: dec_expiry(),
        quotes: SliceQuotes {
            years: YEARS,
            quotes,
        },
    }])
    .unwrap()
}

// Check 1

#[test]
fn m3_10_a_target_equal_to_the_base_gives_equal_weights() {
    let x = terminal(10_000, 1);
    let weights = PathWeights::match_terminal(&x, &base(), &base()).unwrap();
    let n = x.len() as f64;
    for w in weights.values() {
        assert!((w - 1.0 / n).abs() <= 1e-12);
    }
    assert!((weights.effective_sample_size() - n).abs() <= 1e-6);
    assert_eq!(weights, PathWeights::uniform(x.len()).unwrap());
}

// Check 2

#[test]
fn m3_10_weights_are_non_negative_and_sum_to_one() {
    let x = terminal(PATHS, 2);
    let shifted = Lognormal::new(101.0, 0.23, YEARS).unwrap();
    let surface = skewed_surface();
    let skewed = MarketImplied::new(&surface, SPOT, YEARS).unwrap();
    for weights in [
        PathWeights::match_terminal(&x, &base(), &shifted).unwrap(),
        PathWeights::match_terminal(&x, &base(), &skewed).unwrap(),
    ] {
        assert!(weights.values().iter().all(|w| *w >= 0.0));
        let total: f64 = weights.values().iter().sum();
        assert!((total - 1.0).abs() <= 1e-12, "{total}");
    }
}

// Check 3

fn quantiles_match(target: &impl TerminalDistribution, name: &str, seed: u64) {
    let x = terminal(PATHS, seed);
    let weights = PathWeights::match_terminal(&x, &base(), target).unwrap();
    eprintln!(
        "m3_10: {name}, effective sample {:.0} of {PATHS}",
        weights.effective_sample_size()
    );
    for p in PROBABILITIES {
        let want = target.quantile(p);
        let got = weights.quantile(&x, p);
        let error = weights.quantile_error(&x, p, target.pdf(want));
        let gap = (got - want) / error;
        eprintln!(
            "m3_10: {name} {:>2.0}%: {got:.4} against {want:.4} ({gap:+.2} SE)",
            100.0 * p
        );
        assert!(gap.abs() <= 4.0, "{name} at {p}: {gap:+.2} SE");
    }
}

#[test]
fn m3_10_weighted_quantiles_match_a_shifted_lognormal() {
    quantiles_match(
        &Lognormal::new(101.0, 0.23, YEARS).unwrap(),
        "shifted L0",
        3,
    );
}

#[test]
fn m3_10_weighted_quantiles_match_the_skewed_l1_density() {
    let surface = skewed_surface();
    let target = MarketImplied::new(&surface, SPOT, YEARS).unwrap();
    quantiles_match(&target, "skewed L1", 4);
    // The weighting did something: L1's 5th percentile is below the base's.
    assert!(target.quantile(0.05) < base().quantile(0.05) - 0.5);
}

// Check 4

#[test]
fn m3_10_too_small_an_effective_sample_is_refused() {
    let x = terminal(20_000, 5);
    // A target three times as wide leaves almost every weight on the tails.
    let wide = Lognormal::new(SPOT, 0.60, YEARS).unwrap();
    match PathWeights::match_terminal(&x, &base(), &wide) {
        Err(WeightError::LowEffectiveSample { effective, paths }) => {
            eprintln!("m3_10: σ 0.60 target, effective sample {effective:.0} of {paths}");
            assert_eq!(paths, x.len());
            assert!(effective < 0.1 * paths as f64);
        }
        other => panic!("expected LowEffectiveSample, got {other:?}"),
    }
    // A moderate one passes.
    let near = Lognormal::new(SPOT, 0.22, YEARS).unwrap();
    let weights = PathWeights::match_terminal(&x, &base(), &near).unwrap();
    assert!(weights.effective_sample_size() >= 0.1 * x.len() as f64);
    assert_eq!(
        PathWeights::match_terminal(&[], &base(), &near),
        Err(WeightError::NoPaths)
    );
    assert_eq!(
        PathWeights::match_terminal(&[-1.0, 100.0], &base(), &near),
        Err(WeightError::BadDensity { index: 0 })
    );
}

#[test]
fn m3_10_weighted_probabilities_follow_the_target() {
    let x = terminal(PATHS, 6);
    let shifted = Lognormal::new(101.0, 0.23, YEARS).unwrap();
    let weights = PathWeights::match_terminal(&x, &base(), &shifted).unwrap();
    let above: Vec<bool> = x.iter().map(|v| *v > 105.0).collect();
    let p = weights.probability(&above);
    let gap = (p.value - shifted.sf(105.0)) / p.error;
    eprintln!(
        "m3_10: P(S > 105) {:.5} against {:.5} ({gap:+.2} SE)",
        p.value,
        shifted.sf(105.0)
    );
    assert!(gap.abs() <= 4.0);
    let mean_gap = (weights.mean(&x) - 101.0).abs();
    assert!(mean_gap < 0.1, "{mean_gap}");
}
