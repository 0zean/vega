//! Plan unit M10-08, the use case: a profit target and a loss limit in the
//! path statistics, and the prompts they raise. Check numbers refer to
//! docs/PLAN.md. The golden is `m10_08` in `fixtures/goldens/anchors.json`:
//! the generator's own replay on other paths, each leg priced by
//! Black-Scholes itself. The journal, the command and the hedge strip are
//! `apps/desktop/src-tauri/tests/m10_08_exits.rs`; the lines and the fields
//! `apps/desktop/ui/tests/exits.test.tsx`.

use std::collections::BTreeSet;

use vega_app::analysis::{AnalysisRequest, Entry, MarketParams, ModelChoice};
use vega_app::prompts::{Lifecycle, Prompt, prompts};
use vega_app::statistics::{PathStatistics, StatisticsRequest, Weighted, path_statistics};
use vega_domain::{Decimal, Money, Strategy, TimeDelta};
use vega_testkit::fixtures::{anchors, test_chain};
use vega_testkit::strategies::{f1, f2};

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

/// F1's statistics with a target and a limit.
fn managed(target: Option<f64>, limit: Option<f64>) -> PathStatistics {
    let request = StatisticsRequest::standard(on_test(f1(), -150.0), target).with_limit(limit);
    path_statistics(&request, &test_chain().snapshot).unwrap()
}

fn weighted(statistics: &PathStatistics) -> &Weighted {
    statistics
        .weighted
        .value()
        .expect("the weighted figures are available")
}

// Check 4

#[test]
fn m10_08_f1_managed_to_75_and_minus_150_equals_the_seeded_golden() {
    let golden = anchors();
    let (target, limit) = (
        golden.number("m10_08.target"),
        golden.number("m10_08.limit"),
    );
    assert_eq!((target, limit), (75.0, -150.0));
    let stats = managed(Some(target), Some(limit));
    let found = weighted(&stats).managed.expect("both were asked for");
    assert_eq!((found.target, found.limit), (target, limit));

    // Two simulations on different paths: the gap is judged against both
    // standard errors together.
    let truth = golden.number("m10_08.probability");
    let error = found.probability.error.hypot(golden.number("m10_08.error"));
    let gap = (found.probability.value - truth).abs();
    eprintln!(
        "m10_08: managed {:.4} ± {:.4} against {truth:.4} ± {:.4}; median {:?} days against {}",
        found.probability.value,
        found.probability.error,
        golden.number("m10_08.error"),
        found.median_days,
        golden.number("m10_08.median_days"),
    );
    assert!(gap <= 4.0 * error, "{gap} apart, standard error {error}");

    // The median day is a whole number of closes: the two agree to a day.
    let median = f64::from(found.median_days.expect("most paths reach the target"));
    assert!((median - golden.number("m10_08.median_days")).abs() <= 1.0);
}

#[test]
fn m10_08_a_limit_can_only_take_paths_away_from_the_target() {
    let alone = managed(Some(75.0), None);
    let target = weighted(&alone).target.expect("a target was asked for");
    assert_eq!(weighted(&alone).managed, None);

    let mut last = target.probability.value;
    // A tighter limit stops more paths before they get there.
    for limit in [-340.0, -150.0, -60.0, -10.0] {
        let stats = managed(Some(75.0), Some(limit));
        let found = weighted(&stats).managed.expect("both were asked for");
        assert!(
            found.probability.value <= last + 1e-12,
            "{limit}: {} after {last}",
            found.probability.value
        );
        last = found.probability.value;
        // P(target) beside it is the unmanaged one, whatever the limit.
        assert_eq!(weighted(&stats).target, Some(target));
    }
    assert!(last < target.probability.value);
    // A limit beyond the most F1 can lose stops nothing.
    let never = managed(Some(75.0), Some(-1_000.0));
    let found = weighted(&never).managed.unwrap();
    assert_eq!(found.probability, target.probability);
}

#[test]
fn m10_08_a_limit_alone_gives_no_managed_figure_and_f2_takes_a_dollar_target() {
    assert_eq!(weighted(&managed(None, Some(-150.0))).managed, None);
    assert_eq!(weighted(&managed(None, None)).managed, None);

    // F2's profit is unbounded: no P50, but a dollar target and a limit
    // manage it like any other.
    let request =
        StatisticsRequest::standard(on_test(f2(), 459.0), Some(200.0)).with_limit(Some(-200.0));
    let stats = path_statistics(&request, &test_chain().snapshot).unwrap();
    assert!(!stats.p50.is_available());
    let found = weighted(&stats).managed.expect("both were asked for");
    assert!(found.probability.value > 0.0 && found.probability.value < 1.0);
    assert!(found.probability.value <= weighted(&stats).target.unwrap().probability.value);
}

// Check 5, behind the field: a limit that is not a loss is refused.

#[test]
fn m10_08_a_limit_at_or_above_zero_is_refused() {
    let chain = test_chain().snapshot;
    for limit in [0.0, 150.0, f64::NAN, f64::NEG_INFINITY] {
        let request =
            StatisticsRequest::standard(on_test(f1(), -150.0), Some(75.0)).with_limit(Some(limit));
        let refused = path_statistics(&request, &chain).unwrap_err();
        assert!(
            refused.to_string().contains("loss limit"),
            "{limit}: {refused}"
        );
    }
}

// Check 8

fn state(pnl: f64, target: Option<f64>, limit: Option<f64>) -> BTreeSet<Prompt> {
    prompts(&Lifecycle {
        adjusted_delta: 0.0,
        band_half_width: 5.0,
        pnl,
        profit_target: target,
        loss_limit: limit,
        spot: 100.0,
        expected_move: 5.0,
        front_expiry: None,
        shorts: Vec::new(),
        hard_to_borrow: false,
        vols: Vec::new(),
    })
}

#[test]
fn m10_08_profit_at_the_target_and_loss_at_the_limit_each_raise_their_prompt() {
    let only = |prompt: Prompt| BTreeSet::from([prompt]);
    let (target, limit) = (Some(75.0), Some(-150.0));
    // Short of both: nothing.
    assert_eq!(state(74.99, target, limit), BTreeSet::new());
    assert_eq!(state(-149.99, target, limit), BTreeSet::new());
    // At or beyond each.
    assert_eq!(state(75.0, target, limit), only(Prompt::TargetReached));
    assert_eq!(state(120.0, target, limit), only(Prompt::TargetReached));
    assert_eq!(state(-150.0, target, limit), only(Prompt::StopReached));
    assert_eq!(state(-300.0, target, limit), only(Prompt::StopReached));
    // Each on its own.
    assert_eq!(state(-300.0, target, None), BTreeSet::new());
    assert_eq!(state(120.0, None, limit), BTreeSet::new());
    // With neither set, neither is raised, whatever the P&L.
    for pnl in [-1e6, -150.0, 0.0, 75.0, 1e6] {
        assert_eq!(state(pnl, None, None), BTreeSet::new(), "{pnl}");
    }
}
