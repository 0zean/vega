//! Plan unit M3-07: per-leg price grids. Check numbers refer to
//! docs/PLAN.md. F4's legs are valued as its fixture states them: spot
//! 23.41, rate 4%, no carry, vol 1.00, on 2026-11-27, Black-Scholes.

use std::time::{Duration, Instant};

use vega_analytics::price_grid::{GridSpec, LegGrid, PriceGridError};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, MarketPoint, OptionTerms, Pricer};
use vega_domain::{ExerciseStyle, Expiry, Right};
use vega_quant::paths::Uniforms;
use vega_quant::rates::RateCurve;

const SPOT: f64 = 23.41;
const RATE: f64 = 0.04;
const VOL: f64 = 1.00;

/// F4's legs: the Dec 25 call with 21 days left and the Jan 30 call with 49.
const F4_LEGS: [(f64, u32); 2] = [(25.0, 21), (30.0, 49)];

fn rates() -> RateCurve {
    RateCurve::flat(RATE).unwrap()
}

fn grid(strike: f64, days: u32, pricer: &impl Pricer) -> LegGrid {
    LegGrid::build(
        Right::Call,
        ExerciseStyle::American,
        strike,
        days,
        &rates(),
        0.0,
        &GridSpec::around(SPOT, VOL, days),
        pricer,
    )
    .unwrap()
}

/// What the pricer itself says.
fn priced(pricer: &impl Pricer, strike: f64, spot: f64, days: u32, vol: f64) -> f64 {
    pricer.value(
        &OptionTerms {
            right: Right::Call,
            style: ExerciseStyle::American,
            strike,
            years: f64::from(days) / Expiry::DAYS_PER_YEAR,
        },
        &MarketPoint {
            spot,
            rate: RATE,
            carry_yield: 0.0,
            vol,
        },
    )
}

// Check 1

#[test]
fn m3_07_values_at_nodes_equal_the_pricer() {
    for (strike, days) in F4_LEGS {
        let g = grid(strike, days, &BlackScholes);
        let (spots, vols) = (g.spots(), g.vols());
        for left in 1..=days {
            for (j, &vol) in vols.iter().enumerate() {
                for (i, &spot) in spots.iter().enumerate() {
                    let want = priced(&BlackScholes, strike, spot, left, vol);
                    assert!((g.node(left, j, i) - want).abs() <= 1e-12);
                    let looked_up = g.value(spot, left, vol);
                    assert!(!looked_up.clamped());
                    assert!(
                        (looked_up.value - want).abs() <= 1e-12,
                        "{strike} at {spot}, {left} days, vol {vol}: {} vs {want}",
                        looked_up.value
                    );
                }
            }
        }
    }
    // The pricer is whatever the analysis uses: an American tree too.
    let tree = LeisenReimer { steps: 51 };
    let spec = GridSpec {
        spot_points: 5,
        vol_points: 4,
        ..GridSpec::around(SPOT, VOL, 3)
    };
    let g = LegGrid::build(
        Right::Put,
        ExerciseStyle::American,
        25.0,
        3,
        &rates(),
        0.0,
        &spec,
        &tree,
    )
    .unwrap();
    let terms = OptionTerms {
        right: Right::Put,
        style: ExerciseStyle::American,
        strike: 25.0,
        years: 2.0 / Expiry::DAYS_PER_YEAR,
    };
    let point = MarketPoint {
        spot: g.spots()[3],
        rate: RATE,
        carry_yield: 0.0,
        vol: g.vols()[1],
    };
    assert_eq!(g.node(2, 1, 3), tree.value(&terms, &point));
    // At no days left, the payoff.
    assert_eq!(g.value(20.0, 0, VOL).value, 5.0);
}

// Check 2

#[test]
fn m3_07_off_node_values_are_within_a_tenth_of_a_cent() {
    let mut worst = 0.0_f64;
    for (leg, (strike, days)) in F4_LEGS.into_iter().enumerate() {
        let g = grid(strike, days, &BlackScholes);
        let (s_lo, s_hi) = g.spot_range();
        let (v_lo, v_hi) = g.vol_range();
        let mut draws = Uniforms::new(20261129, leg as u64);
        for _ in 0..1_000 {
            let spot = s_lo * (s_hi / s_lo).powf(draws.next_uniform());
            let vol = v_lo * (v_hi / v_lo).powf(draws.next_uniform());
            let left = 1 + draws.next_index(days as usize) as u32;
            let got = g.value(spot, left, vol);
            assert!(!got.clamped(), "{spot} {left} {vol}");
            let error = (got.value - priced(&BlackScholes, strike, spot, left, vol)).abs();
            assert!(
                error <= 0.001,
                "{strike} at {spot}, {left} days, vol {vol}: off by {error}"
            );
            worst = worst.max(error);
        }
    }
    eprintln!("m3_07: worst off-node error ${worst:.2e} per share");
}

// Check 3

#[test]
fn m3_07_queries_outside_the_grid_are_clamped_and_flagged() {
    let (strike, days) = F4_LEGS[1];
    let g = grid(strike, days, &BlackScholes);
    let (s_lo, s_hi) = g.spot_range();
    let (v_lo, v_hi) = g.vol_range();
    // The value at the edge itself, to rounding: ln of an edge node need
    // not land exactly on it.
    let edge = |spot, left, vol| g.value(spot, left, vol).value;
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs().max(1.0);

    let below = g.value(s_lo / 2.0, 10, VOL);
    assert!(below.spot_clamped && !below.vol_clamped && !below.days_clamped);
    assert!(same(below.value, edge(s_lo, 10, VOL)));
    let above = g.value(s_hi * 2.0, 10, VOL);
    assert!(above.spot_clamped);
    assert!(same(above.value, edge(s_hi, 10, VOL)));

    let calm = g.value(SPOT, 10, v_lo / 2.0);
    assert!(calm.vol_clamped && !calm.spot_clamped);
    assert!(same(calm.value, edge(SPOT, 10, v_lo)));
    let wild = g.value(SPOT, 10, v_hi * 2.0);
    assert!(wild.vol_clamped);
    assert!(same(wild.value, edge(SPOT, 10, v_hi)));

    let long = g.value(SPOT, days + 5, VOL);
    assert!(long.days_clamped && long.clamped());
    assert!(same(long.value, edge(SPOT, days, VOL)));

    let nan = g.value(f64::NAN, 10, VOL);
    assert!(nan.spot_clamped && nan.value.is_finite());

    // The edges themselves are inside.
    assert!(!g.value(s_lo, 10, v_hi).clamped());
    assert!(!g.value(SPOT, days, VOL).clamped());
}

// Check 4

#[test]
fn m3_07_each_leg_grid_is_under_a_megabyte() {
    for (strike, days) in F4_LEGS {
        let g = grid(strike, days, &BlackScholes);
        let expected = days as usize * GridSpec::VOL_POINTS * GridSpec::SPOT_POINTS * 8;
        assert_eq!(g.bytes(), expected);
        eprintln!("m3_07: {days}-day leg grid {} bytes", g.bytes());
        assert!(g.bytes() < 1 << 20);
    }
}

#[test]
fn m3_07_malformed_grids_are_refused() {
    let build = |days, spec: GridSpec| {
        LegGrid::build(
            Right::Call,
            ExerciseStyle::European,
            25.0,
            days,
            &rates(),
            0.0,
            &spec,
            &BlackScholes,
        )
        .map(|_| ())
    };
    let spec = GridSpec::around(SPOT, VOL, 21);
    assert_eq!(build(0, spec), Err(PriceGridError::Expired));
    assert_eq!(
        build(
            21,
            GridSpec {
                spot_points: 3,
                ..spec
            }
        ),
        Err(PriceGridError::TooFewPoints)
    );
    assert_eq!(
        build(
            21,
            GridSpec {
                vol_low: spec.vol_high,
                ..spec
            }
        ),
        Err(PriceGridError::BadRange)
    );
    assert_eq!(
        build(
            21,
            GridSpec {
                spot_low: 0.0,
                ..spec
            }
        ),
        Err(PriceGridError::BadRange)
    );
}

// Check 5

/// Times the build this many times and takes the median.
const RUNS: usize = 21;

#[test]
#[ignore = "speed budget: run by `cargo xtask verify --full` in release mode"]
fn m3_07_budget_four_leg_grids_build_under_30ms() {
    // F1's four legs: TEST at 100, vol 0.20, 30 days, no rate.
    let flat = RateCurve::flat(0.0).unwrap();
    let legs = [
        (Right::Put, 90.0),
        (Right::Put, 95.0),
        (Right::Call, 105.0),
        (Right::Call, 110.0),
    ];
    let build = || {
        legs.map(|(right, strike)| {
            LegGrid::build(
                right,
                ExerciseStyle::European,
                strike,
                30,
                &flat,
                0.0,
                &GridSpec::around(100.0, 0.20, 30),
                &BlackScholes,
            )
            .unwrap()
        })
    };
    std::hint::black_box(build());
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(build());
            start.elapsed()
        })
        .collect();
    times.sort();
    let median = times[RUNS / 2];
    eprintln!("m3_07: four 30-day leg grids built in {median:?} (median of {RUNS})");
    assert!(median < Duration::from_millis(30), "{median:?}");
}
