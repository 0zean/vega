//! Plan unit M10-01, the use case: path statistics for an analysis. Check
//! numbers refer to docs/PLAN.md. The engine's side (check 3 on a skewed
//! market) is `crates/vega-analytics/tests/m10_01_path_valuation.rs`; the
//! command and the screen are in `apps/desktop`. Goldens are `m10_01` in
//! `fixtures/goldens/anchors.json`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vega_analytics::historical::FilteredHistory;
use vega_analytics::p50::UNBOUNDED_PROFIT;
use vega_analytics::path_stats::Estimate;
use vega_app::analysis::{
    AnalysisRequest, Distribution, Entry, MarketParams, ModelChoice, VolDynamics, analyze,
};
use vega_app::statistics::{
    LOW_EFFECTIVE_SAMPLE, PATHS, PathStatistics, SEED, StatisticsRequest, Weighted, path_statistics,
};
use vega_domain::{ChainSnapshot, Decimal, Money, Right, Strategy, TimeDelta};
use vega_testkit::fixtures::{anchors, test_chain, uvxy_chain};
use vega_testkit::strategies::{f1, f2, f4, jan_expiry};

fn money(dollars: f64) -> Money {
    Money::new(Decimal::try_from(dollars).unwrap())
}

/// A strategy on TEST's stated market: vol 20%, no rate.
fn on_test(strategy: Strategy, cost: f64) -> AnalysisRequest {
    AnalysisRequest {
        strategy,
        entry: Entry::Cost(money(cost)),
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

/// F4 on UVXY's stated market, entered at its model debit.
fn f4_request(vol_dynamics: VolDynamics) -> AnalysisRequest {
    AnalysisRequest {
        strategy: f4(),
        entry: Entry::Cost(money(anchors().number("f4.net_debit"))),
        market: MarketParams {
            vol: 1.00,
            rate: 0.04,
            carry_yield: 0.0,
        },
        model: ModelChoice {
            vol_dynamics,
            ..ModelChoice::default()
        },
        ..on_test(f4(), 0.0)
    }
}

fn under(mut request: AnalysisRequest, distribution: Distribution) -> AnalysisRequest {
    request.model.distribution = distribution;
    request
}

fn statistics(analysis: AnalysisRequest, chain: &ChainSnapshot) -> PathStatistics {
    path_statistics(&StatisticsRequest::standard(analysis, None), chain).unwrap()
}

fn weighted(statistics: &PathStatistics) -> &Weighted {
    statistics
        .weighted
        .value()
        .expect("the weighted figures are available")
}

fn within(estimate: Estimate, truth: f64, slack: f64, what: &str) {
    let gap = (estimate.value - truth).abs();
    eprintln!(
        "m10_01: {what} {:.6} ± {:.6} against {truth:.6}",
        estimate.value, estimate.error
    );
    assert!(
        gap <= 4.0 * estimate.error + slack,
        "{what}: {} is {gap} from {truth}, standard error {}",
        estimate.value,
        estimate.error
    );
}

/// `days` of returns at about `vol` a year, with variance that clusters:
/// M3-13's seeded generator.
fn history(vol: f64, days: usize) -> Arc<FilteredHistory> {
    let mut state: u64 = 20261129;
    let mut uniform = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    let long_run: f64 = vol * vol / 252.0;
    let mut variance = long_run;
    let mut returns = Vec::new();
    while returns.len() < days {
        let z = (-2.0 * uniform().ln()).sqrt() * (std::f64::consts::TAU * uniform()).cos();
        let r = variance.sqrt() * z;
        variance = 0.1 * long_run + 0.6 * variance + 0.3 * r * r;
        returns.push(r);
    }
    Arc::new(FilteredHistory::from_returns(&returns).unwrap())
}

// Check 1

#[test]
fn m10_01_f1_expected_value_and_cvar_under_l0() {
    let a = anchors();
    let chain = test_chain().snapshot;
    let stats = statistics(on_test(f1(), -150.0), &chain);
    assert_eq!(stats.distribution, Distribution::L0);
    assert_eq!((stats.paths, stats.days), (PATHS, 30));
    // L0's own paths count equally.
    assert!((stats.effective_sample - PATHS as f64).abs() < 1e-6);
    assert_eq!(stats.clamped, 0);

    let figures = weighted(&stats);
    // The entry credit less the model credit: what was collected beyond
    // what the model says the position is worth.
    let edge =
        (a.number("f1.entry_credit_per_share") - a.number("f1.model_credit_per_share")) * 100.0;
    assert!((edge - 47.94).abs() < 0.005, "{edge}");
    assert!((a.number("m10_01.f1.ev") - edge).abs() < 0.001);
    within(figures.expected_value, edge, 0.0, "F1 expected value");

    // The worst 5% all end beyond a long strike, at the max loss, so the
    // estimate's own error is rounding: a hundredth of a cent is allowed.
    let golden = a.number("m10_01.f1.cvar_95");
    assert_eq!(golden, a.number("f1.max_loss"));
    within(figures.cvar, golden, 1e-4, "F1 CVaR 95%");
}

// Check 2

#[test]
fn m10_01_f1_pop_from_the_paths_agrees_and_the_headline_stays_closed_form() {
    let chain = test_chain().snapshot;
    let request = on_test(f1(), -150.0);
    let closed = anchors().number("f1.pop_l0");
    assert!((closed - 0.743703).abs() < 1e-6);
    let stats = statistics(request.clone(), &chain);
    let pop = weighted(&stats).pop;
    within(pop, closed, 0.0, "F1 POP from the paths");
    assert!(pop.error > 0.001, "a simulated share has an error");
    // The analysis's POP is not the simulated one.
    let analysis = analyze(&request, &chain, chain.as_of()).unwrap();
    assert!((analysis.pop - closed).abs() <= 1e-9);
    assert_ne!(analysis.pop, pop.value);
}

// Check 3: each dynamics is valued along the paths. On UVXY's flat market
// the four that read today's vols agree, since every vol there is 100%;
// the engine's test moves them apart on a skewed one.

#[test]
fn m10_01_f4_under_each_vol_dynamics() {
    let chain = uvxy_chain().snapshot;
    let ev = |dynamics: VolDynamics| {
        let stats = statistics(f4_request(dynamics), &chain);
        assert_eq!(stats.days, 21);
        // Out of 20,000 paths over 21 days a few leave ±4.5σ.
        assert!(stats.clamped < 20, "{} lookups clamped", stats.clamped);
        weighted(&stats).expected_value
    };
    let sticky = ev(VolDynamics::StickyStrike);
    // M3-08's quadrature: entered at the model debit, the position earns
    // the rate to the front expiry.
    within(
        sticky,
        anchors().number("m3_08.f4_at_front_expiry.ev"),
        0.0,
        "F4 expected value",
    );
    for same in [VolDynamics::StickyMoneyness, VolDynamics::TermRoll] {
        let other = ev(same.clone());
        assert!(
            (other.value - sticky.value).abs() < 0.01,
            "{same:?}: {other:?} vs {sticky:?}"
        );
    }
    // UVXY's vol rises with its price: the long January calls gain more on
    // the way up than they lose on the way down.
    let beta = ev(VolDynamics::SpotVolBeta { beta_30_days: 0.5 });
    assert!(beta.value > sticky.value + 5.0, "{beta:?} vs {sticky:?}");
    // Ten points more on January's vol is worth about ten points of its
    // vega at the horizon.
    let manual = ev(VolDynamics::Manual {
        offsets: BTreeMap::from([(jan_expiry(), 0.10)]),
    });
    assert!(
        manual.value > sticky.value + 20.0,
        "{manual:?} vs {sticky:?}"
    );
}

// Check 4

#[test]
fn m10_01_f2_has_no_p50_and_takes_a_target() {
    let chain = test_chain().snapshot;
    let request = on_test(f2(), 800.0);
    let stats = statistics(request.clone(), &chain);
    assert_eq!(
        stats.p50.reason().map(|r| r.code().to_string()),
        Some(UNBOUNDED_PROFIT.to_string())
    );
    // Without a target none is reported; the rest is.
    let figures = weighted(&stats);
    assert_eq!(figures.target, None);
    within(
        figures.expected_value,
        anchors().number("m3_08.f2_at_expiry.ev"),
        0.0,
        "F2 expected value",
    );
    // A straddle is short nothing.
    assert!(figures.touches.is_empty());

    let chance = |dollars: f64| {
        let stats = path_statistics(
            &StatisticsRequest::standard(request.clone(), Some(dollars)),
            &chain,
        )
        .unwrap();
        // P50 is still not a share of an unbounded profit.
        assert!(!stats.p50.is_available());
        let target = weighted(&stats).target.expect("a target was asked for");
        assert_eq!(target.dollars, dollars);
        target.probability
    };
    let (small, large) = (chance(100.0), chance(400.0));
    assert!(small.value > large.value, "{small:?} vs {large:?}");
    assert!(large.value > 0.0 && small.value < 1.0);
    // Reaching it at some close is at least as likely as ending there.
    let ending_above = weighted(&stats).pop.value;
    assert!(chance(0.0).value >= ending_above);

    let refused = path_statistics(
        &StatisticsRequest::standard(request, Some(f64::NAN)),
        &chain,
    );
    assert!(refused.is_err());
}

#[test]
fn m10_01_f1_has_a_p50_in_comparable_mode() {
    let chain = test_chain().snapshot;
    let stats = statistics(on_test(f1(), -150.0), &chain);
    let p50 = stats.p50.value().expect("F1's max profit is one amount");
    assert_eq!(p50.paths, PATHS);
    assert_eq!(p50.stopped, 0);
    // Half the max profit at some close is likelier than a profit at
    // expiry is: M3-09's ordering, here against the closed-form POP.
    assert!(p50.probability.value > anchors().number("f1.pop_l0"));
    assert!(p50.probability.value < 1.0);
    assert!(p50.median_days.is_some_and(|d| (1..=30).contains(&d)));
    // Comparable mode ignores the distribution chosen.
    let l1 = statistics(under(on_test(f1(), -150.0), Distribution::L1), &chain);
    assert_eq!(l1.p50, stats.p50);
}

// Check 5

#[test]
fn m10_01_touch_for_f1s_short_strikes() {
    let a = anchors();
    let chain = test_chain().snapshot;
    let stats = statistics(on_test(f1(), -150.0), &chain);
    let touches = &weighted(&stats).touches;
    let which: Vec<(f64, Right)> = touches.iter().map(|t| (t.strike, t.right)).collect();
    assert_eq!(which, [(95.0, Right::Put), (105.0, Right::Call)]);
    within(
        touches[0].probability,
        a.number("m10_01.f1.touch_95"),
        0.002,
        "touch 95",
    );
    within(
        touches[1].probability,
        a.number("m10_01.f1.touch_105"),
        0.002,
        "touch 105",
    );
    // Touching a short strike is likelier than ending beyond it.
    assert!(touches[1].probability.value > 0.3);
}

// Check 6

#[test]
fn m10_01_l1_and_l2_reweight_the_same_paths() {
    let chain = test_chain().snapshot;
    let l0 = statistics(on_test(f1(), -150.0), &chain);

    // F1's chain is flat at 20%, so its implied density is the lognormal:
    // the weights are all but equal and the figures all but L0's.
    let l1 = statistics(under(on_test(f1(), -150.0), Distribution::L1), &chain);
    assert_eq!(l1.distribution, Distribution::L1);
    assert!(
        l1.effective_sample > 0.99 * PATHS as f64,
        "{}",
        l1.effective_sample
    );
    assert!(l1.effective_sample < PATHS as f64);
    let (a, b) = (weighted(&l0), weighted(&l1));
    assert_ne!(a.expected_value.value, b.expected_value.value);
    assert!((a.expected_value.value - b.expected_value.value).abs() < 2.0);
    assert!((a.pop.value - b.pop.value).abs() < 0.005);

    // A history somewhat more volatile than the paths: a real
    // reweighting, still usable, and its POP is the analysis's own L2
    // figure to within the noise.
    let mut request = under(on_test(f1(), -150.0), Distribution::L2);
    request.history = vega_domain::Stat::Value(history(0.26, 2_000));
    let l2 = statistics(request.clone(), &chain);
    assert!(
        l2.effective_sample < 0.95 * PATHS as f64,
        "{}",
        l2.effective_sample
    );
    assert!(l2.effective_sample >= 0.1 * PATHS as f64);
    let closed = analyze(&request, &chain, chain.as_of()).unwrap().pop;
    let pop = weighted(&l2).pop;
    eprintln!(
        "m10_01: L2 POP {:.4} ± {:.4} against {closed:.4}, effective sample {:.0}",
        pop.value, pop.error, l2.effective_sample
    );
    assert!((pop.value - closed).abs() <= 4.0 * pop.error + 0.01);
    assert_ne!(pop.value, weighted(&l0).pop.value);

    // Without the history L2 is refused, as the analysis refuses it.
    let none = path_statistics(
        &StatisticsRequest::standard(under(on_test(f1(), -150.0), Distribution::L2), None),
        &chain,
    );
    assert!(none.unwrap_err().to_string().contains("price history"));
}

#[test]
fn m10_01_a_small_effective_sample_withholds_the_weighted_figures() {
    // A history four times as volatile as the paths: the target's tails
    // are far beyond anything the paths reach, so a handful carry the
    // weight.
    let chain = test_chain().snapshot;
    let mut request = under(on_test(f1(), -150.0), Distribution::L2);
    request.history = vega_domain::Stat::Value(history(0.80, 2_000));
    let stats = statistics(request, &chain);
    eprintln!("m10_01: effective sample {:.0}", stats.effective_sample);
    assert!(stats.effective_sample < 0.1 * PATHS as f64);
    assert!(stats.effective_sample >= 1.0);
    assert_eq!(
        stats.weighted.reason().map(|r| r.code().to_string()),
        Some(LOW_EFFECTIVE_SAMPLE.to_string())
    );
    // P50 counts the paths equally, so it stands.
    assert!(stats.p50.is_available());
}

#[test]
fn m10_01_a_seed_gives_the_same_statistics_and_another_seed_others() {
    let chain = test_chain().snapshot;
    let request = StatisticsRequest::standard(on_test(f1(), -150.0), Some(60.0));
    let first = path_statistics(&request, &chain).unwrap();
    assert_eq!(path_statistics(&request, &chain).unwrap(), first);
    assert_eq!(request.seed, SEED);
    let other = path_statistics(
        &StatisticsRequest {
            seed: SEED + 1,
            paths: 2_000,
            ..request
        },
        &chain,
    )
    .unwrap();
    assert_eq!(other.paths, 2_000);
    assert_ne!(
        weighted(&other).expected_value.value,
        weighted(&first).expected_value.value
    );
    // The target asked for is the one answered.
    assert_eq!(weighted(&first).target.map(|t| t.dollars), Some(60.0));
}

#[test]
fn m10_01_statistics_refuse_what_the_analysis_refuses() {
    let chain = test_chain().snapshot;
    // UVXY's strategy on TEST's chain.
    let wrong = path_statistics(
        &StatisticsRequest::standard(f4_request(VolDynamics::StickyStrike), None),
        &chain,
    );
    assert!(
        wrong
            .unwrap_err()
            .to_string()
            .contains("the chain is for TEST")
    );
}

// Check 8

#[test]
#[ignore = "speed budget: run by `cargo xtask verify --full` in release mode"]
fn m10_01_budget_f4_statistics_on_20000_daily_step_paths_under_200ms() {
    const RUNS: usize = 11;
    let chain = uvxy_chain().snapshot;
    // With a target, so the paths are walked close by close as well as
    // valued at the horizon.
    let request = StatisticsRequest::standard(f4_request(VolDynamics::StickyStrike), Some(50.0));
    assert_eq!(request.paths, 20_000);
    let warm = path_statistics(&request, &chain).unwrap();
    assert_eq!(warm.days, 21);
    assert!(weighted(&warm).target.is_some());
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            let stats = path_statistics(&request, &chain).unwrap();
            let elapsed = start.elapsed();
            std::hint::black_box(stats);
            elapsed
        })
        .collect();
    times.sort();
    let median = times[RUNS / 2];
    eprintln!(
        "m10_01: F4 statistics median {median:?}, slowest {:?}",
        times[RUNS - 1]
    );
    assert!(median < Duration::from_millis(200), "median {median:?}");
}
