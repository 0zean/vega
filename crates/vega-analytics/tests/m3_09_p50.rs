//! Plan unit M3-09: P50 and managed exits. Check numbers refer to
//! docs/PLAN.md. Check 1's golden is `m3_09` in
//! `fixtures/goldens/anchors.json`, from the generator's own replay of the
//! seeded paths and grid lookups.

use std::str::FromStr;

use vega_analytics::forward::CarryCurve;
use vega_analytics::p50::{
    ComparableMarket, ExitRules, P50Error, Target, TargetOdds, UNBOUNDED_PROFIT, comparable,
    comparable_paths, managed,
};
use vega_analytics::path_stats::GridPosition;
use vega_analytics::payoff::{ExpiryPayoff, Extreme};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{Decimal, Money, NaiveDate, Stat, Strategy};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{f2, short_put_spread};

const PATHS: usize = 4_000;
const SEED: u64 = 20261129;

fn date(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn as_of() -> NaiveDate {
    date("2026-11-18")
}

fn expiry() -> NaiveDate {
    date("2026-12-18")
}

fn money(dollars: f64) -> Money {
    Money::new(Decimal::try_from(dollars).unwrap())
}

/// F1's market: TEST at 100, no rate, vol 0.20.
const MARKET: ComparableMarket = ComparableMarket {
    spot: 100.0,
    drift: 0.0,
    vol: 0.20,
};

fn position(strategy: &Strategy, cost: f64) -> GridPosition {
    GridPosition::build(
        strategy,
        money(cost),
        as_of(),
        100.0,
        &RateCurve::flat(0.0).unwrap(),
        &CarryCurve::flat(0.0),
        0.20,
        &BlackScholes,
    )
    .unwrap()
}

/// The spread at its 0.50 credit, and its max profit at expiry.
fn spread() -> (GridPosition, Extreme) {
    let max_profit = ExpiryPayoff::new(&short_put_spread(), money(-50.0))
        .unwrap()
        .max_profit();
    (position(&short_put_spread(), -50.0), max_profit)
}

fn odds(stat: Stat<TargetOdds>) -> TargetOdds {
    stat.value().expect("odds are available").clone()
}

/// The spread under `rules` on the shared seeded paths.
fn spread_odds(rules: &ExitRules) -> TargetOdds {
    let (position, max_profit) = spread();
    let paths = comparable_paths(&MARKET, 30, PATHS, SEED, 8).unwrap();
    odds(
        managed(
            &position,
            &paths,
            as_of(),
            expiry(),
            &0.20,
            rules,
            &max_profit,
        )
        .unwrap(),
    )
}

// Check 1

#[test]
fn m3_09_comparable_mode_equals_the_seeded_golden() {
    let a = anchors();
    let (position, max_profit) = spread();
    assert_eq!(max_profit.amount(), Some(money(50.0)));
    let run = |threads| {
        comparable(
            &position,
            &MARKET,
            as_of(),
            expiry(),
            &max_profit,
            a.integer("m3_09.paths") as usize,
            a.integer("m3_09.seed"),
            threads,
        )
        .unwrap()
    };
    let got = odds(run(8));
    eprintln!(
        "m3_09: P50 {} ({} of {}), median {:?} days",
        got.probability.value, got.hits, got.paths, got.median_days
    );
    assert_eq!(got.hits as u64, a.integer("m3_09.hits"));
    assert_eq!(
        got.probability.value.to_bits(),
        a.number("m3_09.p50").to_bits()
    );
    assert_eq!(
        got.median_days.map(u64::from),
        Some(a.integer("m3_09.median_days"))
    );
    assert_eq!(got.clamped, 0);
    // One thread gives the same answer.
    assert_eq!(odds(run(1)), got);
}

// Check 2

#[test]
fn m3_09_a_higher_target_is_never_likelier() {
    for stop_loss in [None, Some(100.0)] {
        let odds: Vec<f64> = [0.25, 0.50, 0.75, 1.00]
            .iter()
            .map(|&share| {
                let rules = ExitRules {
                    target: Target::ShareOfMaxProfit(share),
                    stop_loss,
                    ..ExitRules::P50
                };
                spread_odds(&rules).probability.value
            })
            .collect();
        eprintln!("m3_09: P(target) at 25/50/75/100% of max profit, stop {stop_loss:?}: {odds:?}");
        assert!(odds.windows(2).all(|p| p[1] <= p[0]), "{odds:?}");
    }
}

// Check 3

#[test]
fn m3_09_p50_is_at_least_the_chance_of_half_max_profit_at_expiry() {
    let (position, _) = spread();
    let paths = comparable_paths(&MARKET, 30, PATHS, SEED, 8).unwrap();
    let p50 = spread_odds(&ExitRules::P50).probability.value;
    let (at_expiry, _) = position.outcomes(paths.terminal(), expiry(), 0.20).unwrap();
    let half = at_expiry.values().iter().filter(|v| **v >= 25.0).count() as f64 / PATHS as f64;
    eprintln!("m3_09: P50 {p50} against {half} at expiry alone");
    assert!(p50 >= half);
}

// Check 4

#[test]
fn m3_09_managed_mode_without_exits_is_comparable_mode() {
    let (position, max_profit) = spread();
    let rules = ExitRules {
        target: Target::ShareOfMaxProfit(0.5),
        stop_loss: None,
        time_exit: None,
        exit_cost: 0.0,
    };
    let managed_odds = spread_odds(&rules);
    let comparable_odds = odds(
        comparable(
            &position,
            &MARKET,
            as_of(),
            expiry(),
            &max_profit,
            PATHS,
            SEED,
            8,
        )
        .unwrap(),
    );
    assert_eq!(
        managed_odds.probability.value.to_bits(),
        comparable_odds.probability.value.to_bits()
    );
    assert_eq!(managed_odds, comparable_odds);
    // A time exit at the horizon, or beyond it, changes nothing either.
    for days in [30, 45] {
        let timed = ExitRules {
            time_exit: Some(days),
            ..rules
        };
        assert_eq!(spread_odds(&timed), comparable_odds);
    }
    // An earlier one can only lower the odds.
    let early = ExitRules {
        time_exit: Some(5),
        ..rules
    };
    assert!(spread_odds(&early).hits <= comparable_odds.hits);
}

// Check 5

#[test]
fn m3_09_unbounded_profit_needs_an_explicit_target() {
    // F2, the long straddle, at its 8.00 debit.
    let max_profit = ExpiryPayoff::new(&f2(), money(800.0)).unwrap().max_profit();
    assert_eq!(max_profit, Extreme::Unbounded);
    let straddle = position(&f2(), 800.0);
    let p50 = comparable(
        &straddle,
        &MARKET,
        as_of(),
        expiry(),
        &max_profit,
        PATHS,
        SEED,
        8,
    )
    .unwrap();
    assert_eq!(
        p50.reason().map(|r| r.code().to_string()),
        Some(UNBOUNDED_PROFIT.to_string())
    );
    // With a target in dollars, P(target) is available.
    let paths = comparable_paths(&MARKET, 30, PATHS, SEED, 8).unwrap();
    let rules = ExitRules {
        target: Target::Dollars(200.0),
        ..ExitRules::P50
    };
    let got = odds(
        managed(
            &straddle,
            &paths,
            as_of(),
            expiry(),
            &0.20,
            &rules,
            &max_profit,
        )
        .unwrap(),
    );
    eprintln!("m3_09: straddle P(+$200) {}", got.probability.value);
    assert!(got.probability.value > 0.0 && got.probability.value < 1.0);
}

// Check 6

#[test]
fn m3_09_an_exit_spread_never_raises_p_target() {
    for stop_loss in [None, Some(60.0)] {
        let mut previous = f64::INFINITY;
        for exit_cost in [0.0, 1.0, 5.0, 15.0] {
            let got = spread_odds(&ExitRules {
                stop_loss,
                exit_cost,
                ..ExitRules::P50
            });
            eprintln!(
                "m3_09: exit cost ${exit_cost}, stop {stop_loss:?}: P(target) {}, stopped {}",
                got.probability.value, got.stopped
            );
            assert!(got.probability.value <= previous);
            previous = got.probability.value;
        }
    }
}

#[test]
fn m3_09_mismatched_paths_and_bad_rules_are_refused() {
    let (position, max_profit) = spread();
    let short = comparable_paths(&MARKET, 20, 10, SEED, 1).unwrap();
    let refused = managed(
        &position,
        &short,
        as_of(),
        expiry(),
        &0.20,
        &ExitRules::P50,
        &max_profit,
    );
    assert_eq!(refused, Err(P50Error::PathsDoNotMatchHorizon));
    let paths = comparable_paths(&MARKET, 30, 10, SEED, 1).unwrap();
    let negative = ExitRules {
        exit_cost: -1.0,
        ..ExitRules::P50
    };
    let refused = managed(
        &position,
        &paths,
        as_of(),
        expiry(),
        &0.20,
        &negative,
        &max_profit,
    );
    assert_eq!(refused, Err(P50Error::BadRule));
    // With a stop at zero loss every path ends at a hit or a stop.
    let tight = ExitRules {
        stop_loss: Some(0.0),
        ..ExitRules::P50
    };
    let got = odds(
        managed(
            &position,
            &paths,
            as_of(),
            expiry(),
            &0.20,
            &tight,
            &max_profit,
        )
        .unwrap(),
    );
    assert_eq!(got.hits + got.stopped, 10);
}
