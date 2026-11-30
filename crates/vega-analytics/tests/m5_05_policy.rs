//! Plan unit M5-05: policy simulation. Check numbers refer to
//! docs/PLAN.md. Paths come from M3-01's engine, seeded.

use vega_analytics::policy::{Hedged, Policy, run, simulate};
use vega_domain::Right;
use vega_quant::black::{self, Market};
use vega_quant::paths::{Gbm, PathSpec, Paths, simulate as simulate_paths};

const SEED: u64 = 20261130;

/// One long call, 100 shares, valued by Black-Scholes on the step's time
/// left: what the hedge simulation sees.
struct LongCall {
    strike: f64,
    vol: f64,
    rate: f64,
    years: f64,
    steps: usize,
}

impl LongCall {
    fn left(&self, step: usize) -> f64 {
        self.years * (self.steps - step) as f64 / self.steps as f64
    }

    fn market(&self, spot: f64) -> Market {
        Market {
            spot,
            rate: self.rate,
            carry_yield: 0.0,
        }
    }
}

impl Hedged for LongCall {
    fn value(&self, step: usize, spot: f64) -> f64 {
        100.0
            * black::price(
                Right::Call,
                &self.market(spot),
                self.strike,
                self.vol,
                self.left(step),
            )
    }

    fn delta(&self, step: usize, spot: f64) -> f64 {
        100.0
            * black::greeks(
                Right::Call,
                &self.market(spot),
                self.strike,
                self.vol,
                self.left(step),
            )
            .delta
    }
}

/// An at-the-money call for 30 days, rehedged once a day.
fn call() -> LongCall {
    LongCall {
        strike: 100.0,
        vol: 0.20,
        rate: 0.0,
        years: 30.0 / 365.0,
        steps: 30,
    }
}

fn paths(count: usize) -> Paths {
    let c = call();
    let spec = PathSpec {
        paths: count,
        steps: c.steps,
        years: c.years,
        seed: SEED,
        antithetic: false,
    };
    simulate_paths(
        &Gbm {
            spot: 100.0,
            drift: 0.0,
            vol: c.vol,
        },
        &spec,
        4,
    )
    .unwrap()
}

// Check 1

#[test]
fn m5_05_an_infinite_band_leaves_every_path_unhedged() {
    let paths = paths(2000);
    let never = Policy {
        half_width: f64::INFINITY,
        cost: 0.002,
    };
    let result = simulate(&call(), &paths, &never, 4);
    assert_eq!(result.trades, 0);
    for o in &result.outcomes {
        assert_eq!(o.hedged.to_bits(), o.unhedged.to_bits());
        assert_eq!(o.cost, 0.0);
    }
    assert_eq!(result.hedged, result.unhedged);
}

// Check 2

#[test]
fn m5_05_daily_rehedging_without_cost_removes_most_of_the_variance() {
    let result = simulate(
        &call(),
        &paths(4000),
        &Policy {
            half_width: 0.0,
            cost: 0.0,
        },
        4,
    );
    let ratio = result.hedged.variance / result.unhedged.variance;
    assert!(
        ratio < 0.10,
        "hedged variance is {:.1}% of unhedged",
        ratio * 100.0
    );
    // Nearly every step trades, 30 a path; the few that do not are paths
    // so far in or out of the money that delta sits at exactly 100 or 0
    // shares from one day to the next.
    assert!(
        result.trades <= 4000 * 30 && result.trades > 4000 * 29,
        "{}",
        result.trades
    );
    assert_eq!(result.mean_cost, 0.0);
}

// Check 3

/// A position whose delta follows a script, one value per step.
struct Scripted {
    deltas: Vec<f64>,
}

impl Hedged for Scripted {
    fn value(&self, _: usize, _: f64) -> f64 {
        0.0
    }

    fn delta(&self, step: usize, _: f64) -> f64 {
        self.deltas[step]
    }
}

#[test]
fn m5_05_costs_on_a_scripted_path_add_up_by_hand() {
    // Three steps: 100 → 102 → 99 → 101, delta 30, 45, 12 shares.
    let path = [100.0, 102.0, 99.0, 101.0];
    let position = Scripted {
        deltas: vec![30.0, 45.0, 12.0],
    };
    let k = 0.002;
    let policy = Policy {
        half_width: 10.0,
        cost: k,
    };
    let got = run(&position, &path, &policy);
    // Step 0: net 30 → sell 20 to reach +10 (hedge −20).
    // Step 1: net 45 − 20 = 25 → sell 15 (hedge −35).
    // Step 2: net 12 − 35 = −23 → buy 13 to reach −10 (hedge −22).
    let by_hand = 20.0 * 100.0 * k + 15.0 * 102.0 * k + 13.0 * 99.0 * k;
    assert!(
        (got.cost - by_hand).abs() <= 1e-12,
        "{} vs {by_hand}",
        got.cost
    );
    assert_eq!(got.trades, 3);
    assert_eq!(got.shares_traded, 48.0);
    // The hedge's gain: −20 × 2 − 35 × (−3) − 22 × 2.
    let gain = -20.0 * 2.0 - 35.0 * -3.0 - 22.0 * 2.0;
    assert!((got.hedged - (gain - by_hand)).abs() <= 1e-12);
}

// Check 4

#[test]
fn m5_05_a_wider_band_never_trades_more() {
    let paths = paths(1000);
    let position = call();
    let widths = [0.0, 1.0, 2.5, 5.0, 10.0, 20.0, 40.0, f64::INFINITY];
    let mut previous: Option<Vec<usize>> = None;
    for width in widths {
        let result = simulate(
            &position,
            &paths,
            &Policy {
                half_width: width,
                cost: 0.002,
            },
            4,
        );
        let trades: Vec<usize> = result.outcomes.iter().map(|o| o.trades).collect();
        if let Some(narrower) = &previous {
            // Path by path, not only in total.
            for (i, (wide, narrow)) in trades.iter().zip(narrower).enumerate() {
                assert!(
                    wide <= narrow,
                    "path {i}: {wide} trades at ±{width} vs {narrow}"
                );
            }
        }
        previous = Some(trades);
    }
}

// Check 5

#[test]
fn m5_05_one_thread_and_eight_agree_to_the_bit() {
    let paths = paths(1001);
    let policy = Policy {
        half_width: 5.0,
        cost: 0.002,
    };
    let one = simulate(&call(), &paths, &policy, 1);
    let eight = simulate(&call(), &paths, &policy, 8);
    assert_eq!(one, eight);
    let bits = |r: &vega_analytics::policy::PolicyResult| {
        r.outcomes
            .iter()
            .map(|o| (o.hedged.to_bits(), o.cost.to_bits()))
            .collect::<Vec<_>>()
    };
    assert_eq!(bits(&one), bits(&eight));
    assert_eq!(one.hedged.mean.to_bits(), eight.hedged.mean.to_bits());
}
