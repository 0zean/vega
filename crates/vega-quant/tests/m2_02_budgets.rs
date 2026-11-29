//! Plan unit M2-02, check 6: the American pricer's speed budget.
//!
//! Timing needs an optimised build and a quiet machine, so this is ignored
//! by default and run by `cargo xtask verify --full` in release mode. It is
//! one of the few places tests read the wall clock.

use std::time::{Duration, Instant};

use vega_domain::Right::Put;
use vega_quant::american;
use vega_quant::black::Market;

/// Times the whole batch this many times and takes the median.
const RUNS: usize = 21;

#[test]
#[ignore = "speed budget: run by `cargo xtask verify --full` in release mode"]
fn m2_02_budget_1200_valuations_at_201_steps_under_16ms() {
    // Puts with a positive rate, so every valuation walks both trees: 60
    // strikes on F3's spot at 20 vols, on F3's January expiry.
    let market = Market {
        spot: 23.41,
        rate: 0.04,
        carry_yield: 0.0,
    };
    let years = 49.0 / 365.0;
    let cases: Vec<(f64, f64)> = (0..60)
        .flat_map(|k| (0..20).map(move |v| (10.0 + 0.5 * f64::from(k), 0.3 + 0.05 * f64::from(v))))
        .collect();
    assert_eq!(cases.len(), 1_200);
    let batch = || -> f64 {
        cases
            .iter()
            .map(|&(strike, vol)| american::value(Put, &market, strike, vol, years, 201))
            .sum()
    };
    std::hint::black_box(batch());
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(batch());
            start.elapsed()
        })
        .collect();
    times.sort();
    let median = times[RUNS / 2];
    eprintln!("m2_02: 1,200 American valuations at 201 steps, median {median:?}");
    assert!(median < Duration::from_millis(16), "median {median:?}");
}
