//! Plan unit M0-17, check 5: speed budgets for `analyze`.
//!
//! Timing needs an optimised build and a quiet machine, so these are
//! ignored by default and run by `cargo xtask verify --full` in release
//! mode. They are the one place tests read the wall clock.

use std::time::{Duration, Instant};

use vega_app::analysis::{AnalysisRequest, Entry, MarketParams, ModelChoice, analyze};
use vega_domain::Right::{Call, Put};
use vega_domain::{Money, Strategy, TimeDelta};
use vega_testkit::fixtures::test_chain;
use vega_testkit::strategies::{dec_expiry, f1, leg};

/// Runs `analyze` this many times and takes the median.
const RUNS: usize = 101;

fn request(strategy: Strategy, cost: &str) -> AnalysisRequest {
    AnalysisRequest {
        strategy,
        entry: Entry::Cost(Money::parse(cost).unwrap()),
        market: MarketParams {
            vol: 0.20,
            rate: 0.0,
            carry_yield: 0.0,
        },
        stale_after: TimeDelta::minutes(15),
        evaluate_on: None,
        model: ModelChoice::default(),
        market_model: None,
        history: vega_domain::Stat::unavailable(vega_app::analysis::NO_HISTORY),
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    }
}

fn median_time(request: &AnalysisRequest) -> Duration {
    let fixture = test_chain();
    let chain = &fixture.snapshot;
    // One untimed run to warm caches.
    analyze(request, chain, chain.as_of()).unwrap();
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            let analysis = analyze(request, chain, chain.as_of()).unwrap();
            let elapsed = start.elapsed();
            std::hint::black_box(analysis);
            elapsed
        })
        .collect();
    times.sort();
    times[RUNS / 2]
}

#[test]
#[ignore = "speed budget: run by `cargo xtask verify --full` in release mode"]
fn m0_17_budget_analyze_f1_under_2ms() {
    let median = median_time(&request(f1(), "-150"));
    eprintln!("m0_17: analyze(F1) median {median:?}");
    assert!(median < Duration::from_millis(2), "median {median:?}");
}

#[test]
#[ignore = "speed budget: run by `cargo xtask verify --full` in release mode"]
fn m0_17_budget_eight_leg_strategy_under_16ms() {
    // Two iron condors and two extra wings: eight legs, one expiry.
    let options = [
        ("85", Put, 1),
        ("90", Put, -1),
        ("93", Put, -1),
        ("96", Put, 1),
        ("104", Call, 1),
        ("107", Call, -1),
        ("110", Call, -1),
        ("115", Call, 1),
    ];
    let strategy = Strategy::new(
        options
            .iter()
            .map(|&(strike, right, n)| leg("TEST", dec_expiry(), strike, right, n)),
    )
    .unwrap();
    assert_eq!(strategy.legs().len(), 8);
    let median = median_time(&request(strategy, "120"));
    eprintln!("m0_17: analyze(8 legs) median {median:?}");
    assert!(median < Duration::from_millis(16), "median {median:?}");
}
