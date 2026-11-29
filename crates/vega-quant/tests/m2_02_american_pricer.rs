//! Plan unit M2-02: the Leisen–Reimer American pricer. Check numbers refer
//! to docs/PLAN.md. The reference grid is `fixtures/quantlib/
//! american_grid.json`, written by `tools/goldens/quantlib_american.py`.

use serde_json::Value;
use vega_domain::Right::{self, Call, Put};
use vega_quant::american;
use vega_quant::black::{self, Market};

fn market(spot: f64, rate: f64, carry_yield: f64) -> Market {
    Market {
        spot,
        rate,
        carry_yield,
    }
}

fn close(got: f64, want: f64, tolerance: f64) {
    assert!(
        (got - want).abs() <= tolerance,
        "{got} vs {want} (±{tolerance})"
    );
}

// Check 1

#[test]
fn m2_02_textbook_put_at_201_steps() {
    let put = american::value(Put, &market(100.0, 0.05, 0.0), 100.0, 0.2, 1.0, 201);
    close(put, 6.0905, 0.002);
}

// Check 2

#[test]
fn m2_02_calls_without_carry_equal_black_scholes_on_f3() {
    let f3 = market(23.41, 0.04, 0.0);
    for (strike, days, want) in [(25.0, 21.0, 1.621428), (30.0, 49.0, 1.460465)] {
        let years = days / 365.0;
        close(
            american::value(Call, &f3, strike, 1.0, years, 201),
            want,
            5e-4,
        );
        // The tree itself, not only the closed form it defers to.
        close(
            american::tree(Call, &f3, strike, 1.0, years, 201).unwrap(),
            want,
            5e-4,
        );
        assert_eq!(
            american::value(Call, &f3, strike, 1.0, years, 201),
            black::price(Call, &f3, strike, 1.0, years)
        );
    }
}

// Check 3

#[test]
fn m2_02_call_with_borrow_is_worth_more_than_the_european() {
    let uvxy = market(23.41, 0.04, 0.30);
    let years = 49.0 / 365.0;
    let american = american::value(Call, &uvxy, 20.0, 1.0, years, 201);
    let european = black::price(Call, &uvxy, 20.0, 1.0, years);
    close(american, 4.7101, 0.003);
    close(european, 4.5450, 5e-5);
    assert!(american > european);
}

// Check 4

/// Rounding noise allowed in a comparison: f64 arithmetic on values of
/// tens of dollars, where vol or strike barely moves the price, differs in
/// the last bits.
const NOISE: f64 = 1e-9;

#[test]
fn m2_02_american_values_keep_their_no_arbitrage_properties() {
    let markets = [
        market(100.0, 0.05, 0.0),
        market(100.0, 0.02, 0.05),
        market(23.41, 0.04, 0.30),
        market(100.0, 0.08, 0.02),
    ];
    for m in &markets {
        for years in [7.0 / 365.0, 0.25, 1.0, 2.0] {
            for right in [Call, Put] {
                let mut last: Option<f64> = None;
                for k in 0..=40 {
                    let strike = m.spot * (0.6 + 0.02 * f64::from(k));
                    let value = american::value(right, m, strike, 0.5, years, 201);
                    let european = black::price(right, m, strike, 0.5, years);
                    let intrinsic = match right {
                        Call => (m.spot - strike).max(0.0),
                        Put => (strike - m.spot).max(0.0),
                    };
                    let tag = format!("{right:?} K={strike} T={years} {m:?}");
                    assert!(value >= european - NOISE, "below European: {tag}");
                    assert!(value >= intrinsic - NOISE, "below intrinsic: {tag}");
                    if let Some(previous) = last {
                        match right {
                            Put => {
                                assert!(value >= previous - NOISE, "put falls with strike: {tag}")
                            }
                            Call => {
                                assert!(value <= previous + NOISE, "call rises with strike: {tag}")
                            }
                        }
                    }
                    last = Some(value);

                    let mut below = 0.0;
                    for vol in [0.05, 0.2, 0.5, 1.0, 2.0] {
                        let v = american::value(right, m, strike, vol, years, 201);
                        assert!(v >= below - NOISE, "falls with vol at {vol}: {tag}");
                        below = v;
                    }
                }
            }
        }
    }
}

// Check 5

struct Case {
    right: Right,
    market: Market,
    strike: f64,
    vol: f64,
    years: f64,
    value: f64,
}

fn grid() -> Vec<Case> {
    let text = include_str!("../../../fixtures/quantlib/american_grid.json");
    let document: Value = serde_json::from_str(text).unwrap();
    document["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let f = |key: &str| c[key].as_f64().unwrap();
            Case {
                right: if c["right"] == "call" { Call } else { Put },
                market: market(f("spot"), f("rate"), f("carry_yield")),
                strike: f("strike"),
                vol: f("vol"),
                years: f("days") / 365.0,
                value: f("value"),
            }
        })
        .collect()
}

/// The largest error over the grid, per 100 of spot, and where.
fn worst_error(steps: u32) -> (f64, String) {
    grid()
        .iter()
        .map(|c| {
            let got = american::value(c.right, &c.market, c.strike, c.vol, c.years, steps);
            let error = (got - c.value).abs() * 100.0 / c.market.spot;
            let at = format!(
                "{:?} S={} K={} r={} q={} vol={} T={:.4}: {got} vs {}",
                c.right,
                c.market.spot,
                c.strike,
                c.market.rate,
                c.market.carry_yield,
                c.vol,
                c.years,
                c.value
            );
            (error, at)
        })
        .fold((0.0, String::new()), |worst, next| {
            if next.0 > worst.0 { next } else { worst }
        })
}

#[test]
fn m2_02_matches_the_quantlib_grid() {
    assert_eq!(grid().len(), 60);
    let (at_201, where_201) = worst_error(201);
    let (at_801, where_801) = worst_error(801);
    eprintln!("m2_02: worst error per 100 of spot: {at_201:.2e} at 201 steps ({where_201})");
    eprintln!("m2_02: worst error per 100 of spot: {at_801:.2e} at 801 steps ({where_801})");
    assert!(at_201 < 2e-3, "201 steps: {at_201:.2e} at {where_201}");
    assert!(at_801 < 5e-4, "801 steps: {at_801:.2e} at {where_801}");
}

// Greeks, which `Pricer` needs beside the value.

#[test]
fn m2_02_tree_greeks_agree_with_black_scholes_where_exercise_is_never_early() {
    let f3 = market(23.41, 0.04, 0.0);
    let years = 21.0 / 365.0;
    let tree = american::greeks(Call, &f3, 25.0, 1.0, years, 201);
    let exact = black::greeks(Call, &f3, 25.0, 1.0, years);
    close(tree.delta, exact.delta, 1e-3);
    close(tree.gamma, exact.gamma, 1e-3);
    close(tree.vega, exact.vega, 1e-3);
    close(tree.rho, exact.rho, 1e-3);
    // One day's decay as a rate per year, against the instantaneous rate.
    close(tree.theta, exact.theta, 0.02 * exact.theta.abs());
}

#[test]
fn m2_02_a_lopsided_tree_falls_back_to_the_deterministic_limit() {
    // Forty points in the money with seven days at 5% vol: d1 is about 74,
    // and the branch probability rounds to 1.
    let m = market(100.0, 0.08, 0.02);
    let years = 7.0 / 365.0;
    assert_eq!(
        american::tree(Call, &m, 60.0, 0.05, years, 101),
        Err(american::Lopsided)
    );
    let european = black::price(Call, &m, 60.0, 0.05, years);
    assert_eq!(
        american::value(Call, &m, 60.0, 0.05, years, 201),
        european.max(40.0)
    );
}
