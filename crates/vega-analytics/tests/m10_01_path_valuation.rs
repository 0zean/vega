//! Plan unit M10-01, the engine's side: a position valued along a path with
//! each leg at the vol its `VolDynamics` gives it, and statistics over
//! weighted paths. Check numbers refer to docs/PLAN.md; the statistics
//! themselves are `crates/vega-app/tests/m10_01_statistics.rs`.

use std::collections::BTreeMap;
use std::str::FromStr;

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::dynamics::{
    ImpliedVols, Manual, SpotVolBeta, StickyMoneyness, StickyStrike, TermRoll, VolDynamics, VolFn,
};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{MultiExpiryProfile, SurfaceMarket};
use vega_analytics::p50::{ExitRules, Target, exits, managed};
use vega_analytics::path_stats::{
    DynamicVols, GridPosition, Outcomes, PathStatsError, touch_by_path, touch_probability,
};
use vega_analytics::payoff::ExpiryPayoff;
use vega_analytics::pricer::BlackScholes;
use vega_analytics::weights::PathWeights;
use vega_domain::{Decimal, Money, NaiveDate};
use vega_quant::paths::{Gbm, PathSpec, simulate};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{f1, f4, jan_expiry};

fn date(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn money(dollars: f64) -> Money {
    Money::new(Decimal::try_from(dollars).unwrap())
}

const UVXY_SPOT: f64 = 23.41;

/// UVXY's vols on 2026-11-27 with a skew and a falling term structure, so
/// every dynamics gives each leg a vol of its own that moves with spot or
/// time: 100% at the 25 strike and 21 days.
fn skewed(strike: f64, days: f64) -> f64 {
    1.0 + 0.25 * (25.0 / strike).ln() - 0.1 * (days - 21.0) / 28.0
}

fn uvxy_vols() -> VolFn<fn(f64, f64) -> f64> {
    VolFn {
        today: date("2026-11-27"),
        spot: UVXY_SPOT,
        vol: skewed,
    }
}

// Check 3

#[test]
fn m10_01_f4_path_pnl_at_the_horizon_equals_the_profile_under_each_dynamics() {
    let vols = uvxy_vols();
    let rates = RateCurve::flat(0.04).unwrap();
    let carry = CarryCurve::flat(0.0);
    let horizon = date("2026-12-18");
    let cost = money(anchors().number("f4.net_debit"));
    let years = 21.0 / 365.0;
    let forward = UVXY_SPOT * (0.04_f64 * years).exp();
    let terminals = Lognormal::new(forward, 1.0, years)
        .unwrap()
        .sample(20261202, 1_000);

    let all: Vec<(&str, Box<dyn VolDynamics>)> = vec![
        ("sticky strike", Box::new(StickyStrike)),
        ("sticky moneyness", Box::new(StickyMoneyness)),
        ("spot-vol beta", Box::new(SpotVolBeta { beta_30_days: 0.5 })),
        ("term roll", Box::new(TermRoll)),
        (
            "manual",
            Box::new(Manual {
                offsets: BTreeMap::from([(jan_expiry(), 0.10)]),
            }),
        ),
    ];
    let mut jan_vols_at_30 = Vec::new();
    for (name, dynamics) in &all {
        let market = SurfaceMarket {
            rates: &rates,
            carry: &carry,
            vols: &vols,
            dynamics: dynamics.as_ref(),
        };
        let position = GridPosition::on_market(&f4(), cost, &market, 1.0, &BlackScholes).unwrap();
        let profile = MultiExpiryProfile::new(&f4(), cost, market, BlackScholes).unwrap();
        let at_horizon = profile.at(horizon).unwrap();
        let leg_vols = DynamicVols {
            vols: &vols,
            dynamics: dynamics.as_ref(),
        };
        let mut worst: f64 = 0.0;
        for &spot in &terminals {
            let path = position.pnl_with(spot, horizon, &leg_vols).unwrap();
            assert!(!path.clamped, "{name}: {spot} is outside the grid");
            worst = worst.max((path.pnl - at_horizon.pnl_at(spot)).abs());
        }
        eprintln!("m10_01: {name}, largest gap ${worst:.6}");
        assert!(worst <= 0.01, "{name}: ${worst}");
        // The January leg's vol with spot at 30 on the horizon.
        jan_vols_at_30.push(vega_analytics::path_stats::LegVols::vol(
            &leg_vols,
            30.0,
            jan_expiry(),
            30.0,
            horizon,
        ));
    }
    // The five dynamics are five different valuations here, not one.
    for (i, a) in jan_vols_at_30.iter().enumerate() {
        for b in &jan_vols_at_30[i + 1..] {
            assert!((a - b).abs() > 0.005, "{jan_vols_at_30:?}");
        }
    }
}

#[test]
fn m10_01_one_vol_for_every_leg_is_the_special_case_it_was() {
    // On a flat market under sticky strike each leg's vol is the one vol,
    // so the position built on the market values as M3-08's does.
    let flat = VolFn {
        today: date("2026-11-27"),
        spot: UVXY_SPOT,
        vol: |_: f64, _: f64| 1.0,
    };
    let rates = RateCurve::flat(0.04).unwrap();
    let carry = CarryCurve::flat(0.0);
    let market = SurfaceMarket {
        rates: &rates,
        carry: &carry,
        vols: &flat,
        dynamics: &StickyStrike,
    };
    let cost = money(anchors().number("f4.net_debit"));
    let on_market = GridPosition::on_market(&f4(), cost, &market, 1.0, &BlackScholes).unwrap();
    let one_vol = GridPosition::build(
        &f4(),
        cost,
        flat.today(),
        UVXY_SPOT,
        &rates,
        &carry,
        1.0,
        &BlackScholes,
    )
    .unwrap();
    let leg_vols = DynamicVols {
        vols: &flat,
        dynamics: &StickyStrike,
    };
    for (spot, day) in [
        (18.0, "2026-12-01"),
        (23.41, "2026-12-10"),
        (33.0, "2026-12-18"),
    ] {
        let a = on_market.pnl_with(spot, date(day), &leg_vols).unwrap();
        let b = one_vol.pnl_at(spot, date(day), 1.0).unwrap();
        assert!((a.pnl - b.pnl).abs() < 0.01, "{spot} on {day}: {a:?} {b:?}");
    }
    assert_eq!(
        on_market.pnl_with(23.0, date("2026-12-19"), &leg_vols),
        Err(PathStatsError::BadHorizon)
    );
    assert_eq!(on_market.date_after(21), date("2026-12-18"));
}

/// F1 on TEST: 30 daily steps of GBM at 20% with no drift.
fn test_paths(paths: usize, seed: u64) -> vega_quant::paths::Paths {
    let spec = PathSpec {
        paths,
        steps: 30,
        years: 30.0 / 365.0,
        seed,
        antithetic: false,
    };
    let gbm = Gbm {
        spot: 100.0,
        drift: 0.0,
        vol: 0.20,
    };
    simulate(&gbm, &spec, 4).unwrap()
}

fn f1_position() -> GridPosition {
    GridPosition::build(
        &f1(),
        money(-150.0),
        date("2026-11-18"),
        100.0,
        &RateCurve::flat(0.0).unwrap(),
        &CarryCurve::flat(0.0),
        0.20,
        &BlackScholes,
    )
    .unwrap()
}

// Checks 1 and 5, the weighted estimators: with equal weights they are the
// unweighted ones.

#[test]
fn m10_01_equal_weights_give_the_unweighted_statistics() {
    let paths = test_paths(4_000, 11);
    let (outcomes, _) = f1_position()
        .outcomes(paths.terminal(), date("2026-12-18"), 0.20)
        .unwrap();
    let weights = PathWeights::uniform(paths.len()).unwrap();
    let pnl = outcomes.values();

    let ev = weights.estimate(pnl);
    let plain = outcomes.expected_value();
    assert!((ev.value - plain.value).abs() < 1e-9);
    // n in place of n − 1 under the root.
    assert!((ev.error / plain.error - 1.0).abs() < 1e-3);

    // F1's worst 5% all end at its max loss, where the error is nothing
    // but rounding: the errors are compared on the worst half.
    let cvar = weights.cvar(pnl, 0.95).unwrap();
    let plain = outcomes.cvar(0.95).unwrap();
    assert!(
        (cvar.value - plain.value).abs() < 1e-9,
        "{cvar:?} {plain:?}"
    );
    let cvar = weights.cvar(pnl, 0.5).unwrap();
    let plain = outcomes.cvar(0.5).unwrap();
    assert!(
        (cvar.value - plain.value).abs() < 1e-9,
        "{cvar:?} {plain:?}"
    );
    assert!(
        (cvar.error / plain.error - 1.0).abs() < 1e-6,
        "{cvar:?} {plain:?}"
    );

    let by_path = touch_by_path(&paths, 105.0, 0.20).unwrap();
    let touch = weights.estimate(&by_path);
    let plain = touch_probability(&paths, 105.0, 0.20).unwrap();
    assert!((touch.value - plain.value).abs() < 1e-12);

    assert_eq!(weights.cvar(pnl, 1.0), Err(PathStatsError::BadLevel));
    assert_eq!(
        weights.cvar(&pnl[1..], 0.95),
        Err(PathStatsError::BadOutcomes)
    );
}

#[test]
fn m10_01_weighted_cvar_is_the_mean_of_the_worst_weight() {
    // Four outcomes weighted 0.4, 0.3, 0.2, 0.1 from the worst up, by a
    // target with those odds on four points.
    let pnl = [-10.0, -4.0, 2.0, 8.0];
    let weights = weights_of(&[0.4, 0.3, 0.2, 0.1]);
    // The worst half of the weight: all of −10 and a third of −4's.
    let cvar = weights.cvar(&pnl, 0.5).unwrap();
    assert!((cvar.value - (0.4 * -10.0 + 0.1 * -4.0) / 0.5).abs() < 1e-12);
    // The worst 40% is −10 alone.
    assert!((weights.cvar(&pnl, 0.6).unwrap().value + 10.0).abs() < 1e-12);
    assert!((weights.estimate(&pnl).value - (-4.0 - 1.2 + 0.4 + 0.8)).abs() < 1e-12);
}

/// Weights in the given proportions, through a target that has them.
fn weights_of(shares: &[f64]) -> PathWeights {
    struct Points(Vec<f64>);
    impl TerminalDistribution for Points {
        fn pdf(&self, x: f64) -> f64 {
            self.0[x as usize]
        }
        fn cdf(&self, _: f64) -> f64 {
            unreachable!()
        }
        fn quantile(&self, _: f64) -> f64 {
            unreachable!()
        }
        fn mean(&self) -> f64 {
            unreachable!()
        }
        fn sample(&self, _: u64, _: usize) -> Vec<f64> {
            unreachable!()
        }
    }
    let at: Vec<f64> = (0..shares.len()).map(|i| i as f64).collect();
    let weights = PathWeights::match_terminal(
        &at,
        &Points(vec![1.0; shares.len()]),
        &Points(shares.to_vec()),
    )
    .unwrap();
    for (w, s) in weights.values().iter().zip(shares) {
        assert!((w - s).abs() < 1e-12);
    }
    weights
}

// P50 and P(target): every path's own exit

#[test]
fn m10_01_exits_path_by_path_agree_with_the_managed_odds() {
    let paths = test_paths(2_000, 12);
    let position = f1_position();
    let max_profit = ExpiryPayoff::new(&f1(), money(-150.0))
        .unwrap()
        .max_profit();
    let (as_of, horizon) = (date("2026-11-18"), date("2026-12-18"));
    let odds = managed(
        &position,
        &paths,
        as_of,
        horizon,
        &0.20,
        &ExitRules::P50,
        &max_profit,
    )
    .unwrap();
    let odds = odds.value().unwrap();
    let each = exits(
        &position,
        &paths,
        as_of,
        horizon,
        &0.20,
        &ExitRules::P50,
        &max_profit,
    )
    .unwrap();
    let each = each.value().unwrap();
    assert_eq!(&each.odds(), odds);
    assert_eq!(each.target_day.len(), 2_000);
    assert_eq!(each.reached().iter().filter(|r| **r).count(), odds.hits);
    // A path that reached the target did so on a close from 1 to 30.
    assert!(
        each.target_day
            .iter()
            .flatten()
            .all(|d| (1..=30).contains(d))
    );
    // Equal weights give the same probability.
    let weighted = PathWeights::uniform(2_000)
        .unwrap()
        .probability(&each.reached());
    assert!((weighted.value - odds.probability.value).abs() < 1e-12);

    // A dollar target needs no max profit, and a higher one is reached by
    // no more paths.
    let reach = |dollars: f64| {
        let rules = ExitRules {
            target: Target::Dollars(dollars),
            ..ExitRules::P50
        };
        exits(
            &position,
            &paths,
            as_of,
            horizon,
            &0.20,
            &rules,
            &max_profit,
        )
        .unwrap()
        .value()
        .unwrap()
        .reached()
        .iter()
        .filter(|r| **r)
        .count()
    };
    assert_eq!(reach(75.0), odds.hits);
    assert!(reach(140.0) < reach(75.0));
    let _ = Outcomes::new(vec![0.0, 1.0]);
}
