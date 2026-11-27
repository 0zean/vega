//! Plan unit M0-09: implied vol of European options. Check numbers refer to
//! docs/PLAN.md; F3 is the synthetic UVXY chain.

use vega_domain::Right::{self, Call, Put};
use vega_domain::{QuoteQuality, TimeDelta};
use vega_quant::black::{self, Market, black76};
use vega_quant::implied_vol::{ImpliedVolError, MAX_EVALUATIONS, implied_vol, solve};
use vega_testkit::fixtures::uvxy_chain;

const FORWARD: f64 = 100.0;
const DISCOUNT: f64 = 0.97;

const VOLS: [f64; 4] = [0.05, 0.2, 1.0, 3.0];
const MONEYNESS: [f64; 5] = [0.5, 0.8, 1.0, 1.25, 2.0];
const YEARS: [f64; 3] = [1.0 / 365.0, 30.0 / 365.0, 1.0];

/// Vega per 1.00 of volatility for an option on a forward.
fn vega(strike: f64, vol: f64, years: f64) -> f64 {
    let sd = vol * years.sqrt();
    let d1 = ((FORWARD / strike).ln() + 0.5 * sd * sd) / sd;
    DISCOUNT * FORWARD * vega_quant::normal::pdf(d1) * years.sqrt()
}

fn intrinsic(right: Right, strike: f64) -> f64 {
    DISCOUNT
        * match right {
            Call => (FORWARD - strike).max(0.0),
            Put => (strike - FORWARD).max(0.0),
        }
}

/// Every (right, strike, vol, years) of the plan's grid: 120 cases.
fn grid() -> Vec<(Right, f64, f64, f64)> {
    let mut cases = Vec::new();
    for vol in VOLS {
        for moneyness in MONEYNESS {
            for years in YEARS {
                for right in [Call, Put] {
                    cases.push((right, FORWARD * moneyness, vol, years));
                }
            }
        }
    }
    cases
}

// Check 1

#[test]
fn m0_09_round_trip_reproduces_the_price() {
    let mut solved = 0;
    for (right, strike, vol, years) in grid() {
        let price = black76(right, FORWARD, strike, vol, years, DISCOUNT);
        let time_value = price - intrinsic(right, strike);
        if time_value < 1e-10 * FORWARD {
            continue;
        }
        let what = format!("{right:?} K {strike} vol {vol} T {years}");
        let found = implied_vol(right, price, FORWARD, strike, years, DISCOUNT)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        let repriced = black76(right, FORWARD, strike, found, years, DISCOUNT);
        assert!(
            (repriced - price).abs() <= 1e-12 * FORWARD,
            "{what}: repriced {repriced:e} against {price:e}"
        );
        solved += 1;
    }
    assert!(solved >= 80, "only {solved} of 120 cases had time value");
}

#[test]
fn m0_09_round_trip_recovers_the_volatility_where_vega_is_meaningful() {
    let mut checked = 0;
    for (right, strike, vol, years) in grid() {
        if vega(strike, vol, years) < 1e-4 * FORWARD {
            continue;
        }
        let price = black76(right, FORWARD, strike, vol, years, DISCOUNT);
        let found = implied_vol(right, price, FORWARD, strike, years, DISCOUNT).unwrap();
        assert!(
            (found - vol).abs() <= 1e-8,
            "{right:?} K {strike} vol {vol} T {years}: found {found}"
        );
        checked += 1;
    }
    assert!(checked >= 60, "only {checked} of 120 cases had enough vega");
}

#[test]
fn m0_09_calls_and_puts_at_one_strike_imply_the_same_volatility() {
    for strike in [80.0, 100.0, 125.0] {
        let call = black76(Call, FORWARD, strike, 0.35, 0.5, DISCOUNT);
        let put = black76(Put, FORWARD, strike, 0.35, 0.5, DISCOUNT);
        let from_call = implied_vol(Call, call, FORWARD, strike, 0.5, DISCOUNT).unwrap();
        let from_put = implied_vol(Put, put, FORWARD, strike, 0.5, DISCOUNT).unwrap();
        assert!((from_call - from_put).abs() <= 1e-12, "strike {strike}");
    }
}

// Check 2

#[test]
fn m0_09_a_price_below_intrinsic_is_rejected() {
    // Intrinsic of the 80 call is 0.97 * 20 = 19.4.
    assert_eq!(
        implied_vol(Call, 19.0, FORWARD, 80.0, 1.0, DISCOUNT),
        Err(ImpliedVolError::BelowIntrinsic)
    );
    assert_eq!(
        implied_vol(Put, 19.0, FORWARD, 120.0, 1.0, DISCOUNT),
        Err(ImpliedVolError::BelowIntrinsic)
    );
    assert_eq!(
        implied_vol(Call, -0.01, FORWARD, 120.0, 1.0, DISCOUNT),
        Err(ImpliedVolError::BelowIntrinsic)
    );
}

#[test]
fn m0_09_a_price_at_or_above_the_upper_bound_is_rejected() {
    // A call can never be worth the discounted forward; a put, the discounted strike.
    for price in [DISCOUNT * FORWARD, DISCOUNT * FORWARD + 1.0] {
        assert_eq!(
            implied_vol(Call, price, FORWARD, 100.0, 1.0, DISCOUNT),
            Err(ImpliedVolError::AboveUpperBound)
        );
    }
    assert_eq!(
        implied_vol(Put, DISCOUNT * 120.0, FORWARD, 120.0, 1.0, DISCOUNT),
        Err(ImpliedVolError::AboveUpperBound)
    );
}

#[test]
fn m0_09_other_unsolvable_inputs_are_named() {
    assert_eq!(
        implied_vol(Call, 19.4, FORWARD, 80.0, 1.0, 0.97),
        Err(ImpliedVolError::NoTimeValue),
        "price exactly at intrinsic"
    );
    assert_eq!(
        implied_vol(Call, 0.0, FORWARD, 120.0, 1.0, DISCOUNT),
        Err(ImpliedVolError::NoTimeValue),
        "a worthless out-of-the-money option"
    );
    assert_eq!(
        implied_vol(Call, 5.0, FORWARD, 100.0, 0.0, DISCOUNT),
        Err(ImpliedVolError::Expired)
    );
    for (price, forward, strike, discount) in [
        (f64::NAN, 100.0, 100.0, 0.97),
        (5.0, 0.0, 100.0, 0.97),
        (5.0, 100.0, -1.0, 0.97),
        (5.0, 100.0, 100.0, 0.0),
        (5.0, f64::INFINITY, 100.0, 0.97),
    ] {
        assert_eq!(
            implied_vol(Call, price, forward, strike, 1.0, discount),
            Err(ImpliedVolError::InvalidInput)
        );
    }
}

// Check 3

#[test]
fn m0_09_no_solve_exceeds_the_evaluation_budget() {
    assert_eq!(MAX_EVALUATIONS, 64);
    let mut worst = 0;
    let mut solves = 0;

    let extreme_vols = [0.01, 0.05, 0.2, 1.0, 3.0, 5.0, 20.0];
    let wide_moneyness = [0.2, 0.5, 0.8, 0.99, 1.0, 1.01, 1.25, 2.0, 5.0];
    for vol in extreme_vols {
        for moneyness in wide_moneyness {
            for years in [1.0 / 365.0, 30.0 / 365.0, 1.0, 3.0] {
                for right in [Call, Put] {
                    let strike = FORWARD * moneyness;
                    let price = black76(right, FORWARD, strike, vol, years, DISCOUNT);
                    // Solvable or not, the budget holds: `solve` cannot report
                    // more than it is allowed to spend.
                    if let Ok(solution) = solve(right, price, FORWARD, strike, years, DISCOUNT) {
                        assert!(solution.evaluations <= MAX_EVALUATIONS);
                        assert!(solution.evaluations >= 1);
                        worst = worst.max(solution.evaluations);
                        solves += 1;
                    }
                }
            }
        }
    }
    assert!(solves >= 300, "only {solves} cases solved");
    // Well inside the ceiling in practice; a regression here means the
    // solver has started falling back to bisection.
    assert!(worst <= 32, "worst case took {worst} evaluations");
}

// Check 4

#[test]
fn m0_09_f3_mids_invert_to_the_volatility_the_chain_was_built_with() {
    let chain = uvxy_chain();
    let snapshot = &chain.snapshot;
    let as_of = snapshot.as_of();
    let market = Market {
        spot: snapshot.spot().as_f64(),
        rate: chain.model.rate,
        carry_yield: chain.model.carry_yield,
    };
    assert_eq!(chain.model.volatility, 1.0);

    let mut inverted = 0;
    for slice in snapshot.slices() {
        let years = slice.expiry().year_fraction(as_of.date_naive());
        let (forward, discount) = (market.forward(years), market.discount(years));
        for right in [Call, Put] {
            for row in slice.side(right).rows() {
                if row.quote.quality(as_of, TimeDelta::seconds(30)) != QuoteQuality::TwoSided {
                    continue;
                }
                let strike = row.contract.strike.as_f64();
                if black::greeks(right, &market, strike, 1.0, years).vega < 0.05 {
                    continue;
                }
                let mid = row.quote.mid().as_f64();
                let found = implied_vol(right, mid, forward, strike, years, discount)
                    .unwrap_or_else(|e| panic!("{:?}: {e}", row.contract));
                assert!(
                    (found - 1.0).abs() <= 1e-4,
                    "{:?}: implied {found}",
                    row.contract
                );
                inverted += 1;
            }
        }
    }
    assert!(
        inverted >= 120,
        "only {inverted} of 164 quotes were inverted"
    );
}

#[test]
fn m0_09_nearly_worthless_options_still_recover_their_volatility() {
    // Far out of the money and worth next to nothing, yet the price is well
    // above rounding relative to its own size, so the answer is determined.
    let cases = [
        (Call, 125.0, 0.2, 1.0 / 365.0),
        (Put, 80.0, 0.2, 1.0 / 365.0),
        (Call, 200.0, 0.05, 1.0),
        (Put, 20.0, 0.2, 30.0 / 365.0),
        (Call, 500.0, 1.0, 1.0 / 365.0),
    ];
    for (right, strike, vol, years) in cases {
        let price = black76(right, FORWARD, strike, vol, years, DISCOUNT);
        assert!(
            price > 0.0 && price < 1e-30,
            "{right:?} {strike}: {price:e}"
        );
        let solution = solve(right, price, FORWARD, strike, years, DISCOUNT).unwrap();
        assert!(
            (solution.vol - vol).abs() <= 1e-9 * vol,
            "{right:?} {strike}: found {} for {vol}",
            solution.vol
        );
        assert!(solution.evaluations <= 24);
    }
}
