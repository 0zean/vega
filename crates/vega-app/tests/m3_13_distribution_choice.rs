//! Plan unit M3-13, engine side: the analysis computes POP, the ±1σ lines
//! and the density under the chosen distribution, and POP under every
//! one. The screen's checks are Vitest tests in `apps/desktop/ui`.

use std::str::FromStr;
use std::sync::Arc;

use vega_analytics::historical::FilteredHistory;
use vega_app::analysis::{
    AnalysisRequest, Distribution, Entry, MarketParams, ModelChoice, NO_HISTORY, analyze,
};
use vega_domain::{Decimal, Money, Stat, TimeDelta};
use vega_testkit::fixtures::{anchors, test_chain};
use vega_testkit::strategies::f1;

fn request(distribution: Distribution, history: Option<Arc<FilteredHistory>>) -> AnalysisRequest {
    let history = history.map_or(Stat::unavailable(NO_HISTORY), Stat::Value);
    AnalysisRequest {
        strategy: f1(),
        entry: Entry::Cost(Money::new(Decimal::from_str("-150").unwrap())),
        market: MarketParams {
            vol: 0.20,
            rate: 0.0,
            carry_yield: 0.0,
        },
        stale_after: TimeDelta::minutes(15),
        evaluate_on: None,
        model: ModelChoice {
            distribution,
            ..ModelChoice::default()
        },
        market_model: None,
        history,
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    }
}

/// 2,000 days of returns at about 20% a year, with variance that clusters:
/// each day's variance moves toward the last day's squared return. A small
/// seeded generator, so the test needs nothing below `vega-analytics`.
fn history() -> Arc<FilteredHistory> {
    let mut state: u64 = 20261129;
    let mut uniform = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    let long_run: f64 = 0.04 / 252.0;
    let mut variance = long_run;
    let mut returns = Vec::new();
    while returns.len() < 2_000 {
        let z = (-2.0 * uniform().ln()).sqrt() * (std::f64::consts::TAU * uniform()).cos();
        let r = variance.sqrt() * z;
        variance = 0.1 * long_run + 0.6 * variance + 0.3 * r * r;
        returns.push(r);
    }
    Arc::new(FilteredHistory::from_returns(&returns).unwrap())
}

#[test]
fn m3_13_l0_is_the_default_and_unchanged() {
    let chain = test_chain().snapshot;
    let a = analyze(&request(Distribution::L0, None), &chain, chain.as_of()).unwrap();
    assert_eq!(a.assumptions.distribution, Distribution::L0);
    assert_eq!(ModelChoice::default().distribution, Distribution::L0);
    assert!((a.pop - anchors().number("f1.pop_l0")).abs() <= 1e-9);
    assert_eq!(a.comparison[0].pop, Stat::Value(a.pop));
    // Without a history L2 is listed, unavailable, with why.
    assert_eq!(a.comparison[2].distribution, Distribution::L2);
    assert_eq!(
        a.comparison[2].pop.reason().map(|r| r.code().to_string()),
        Some(NO_HISTORY.to_string())
    );
}

#[test]
fn m3_13_l1_on_the_flat_fixture_reads_as_l0_and_l2_needs_history() {
    let chain = test_chain().snapshot;
    let l0 = analyze(&request(Distribution::L0, None), &chain, chain.as_of()).unwrap();
    let l1 = analyze(&request(Distribution::L1, None), &chain, chain.as_of()).unwrap();
    assert_eq!(l1.assumptions.distribution, Distribution::L1);
    // F1's chain is flat at 20%, so the implied density is the lognormal's
    // to the precision of its quotes.
    assert!((l1.pop - l0.pop).abs() < 1e-3, "{} vs {}", l1.pop, l0.pop);
    assert!((l1.percentiles.low - l0.percentiles.low).abs() < 0.05);
    assert!((l1.percentiles.high - l0.percentiles.high).abs() < 0.05);
    // Same curves; only the distribution's outputs differ.
    assert_eq!(l1.at_horizon, l0.at_horizon);

    let refused = analyze(&request(Distribution::L2, None), &chain, chain.as_of());
    assert!(refused.is_err());

    let with = analyze(
        &request(Distribution::L2, Some(history())),
        &chain,
        chain.as_of(),
    )
    .unwrap();
    assert_eq!(with.assumptions.distribution, Distribution::L2);
    assert_eq!(with.comparison[2].pop, Stat::Value(with.pop));
    assert!(with.percentiles.low < with.percentiles.median);
    assert!(with.percentiles.median < with.percentiles.high);
    let mass: f64 = with
        .grid
        .windows(2)
        .zip(with.density.windows(2))
        .map(|(x, d)| 0.5 * (d[0] + d[1]) * (x[1] - x[0]))
        .sum();
    assert!(mass > 0.95 && mass <= 1.0 + 1e-6, "{mass}");
}
