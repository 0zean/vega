//! Plan unit M0-08: normal distribution, Black-76, Greeks. Check numbers
//! refer to docs/PLAN.md.

use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use vega_domain::Right::{self, Call, Put};
use vega_quant::black::{self, Market, black76};
use vega_quant::normal;
use vega_testkit::fixtures::anchors;

fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual:e} is not within {tolerance:e} of {expected:e}"
    );
}

fn assert_relative(actual: f64, expected: f64, tolerance: f64, what: &str) {
    let scale = expected.abs().max(1e-12);
    assert!(
        (actual - expected).abs() <= tolerance * scale,
        "{what}: {actual:e} is not within {tolerance:e} (relative) of {expected:e}"
    );
}

// Check 1

#[test]
fn m0_08_normal_anchors() {
    assert_eq!(normal::cdf(0.0), 0.5);
    assert_close(normal::cdf(1.96), 0.9750021048517796, 1e-14, "cdf(1.96)");
    assert_close(normal::cdf(-1.0), 0.15865525393145713, 1e-14, "cdf(-1)");
    assert_close(normal::pdf(0.0), 0.3989422804014327, 1e-14, "pdf(0)");
}

#[test]
fn m0_08_normal_agrees_with_the_generated_anchors() {
    let a = anchors();
    assert_close(
        normal::cdf(1.96),
        a.number("normal.cdf_1_96"),
        1e-12,
        "cdf(1.96)",
    );
    assert_close(
        normal::cdf(-1.0),
        a.number("normal.cdf_minus_1"),
        1e-12,
        "cdf(-1)",
    );
    assert_close(normal::pdf(0.0), a.number("normal.pdf_0"), 1e-12, "pdf(0)");
}

#[test]
fn m0_08_normal_cdf_is_symmetric_and_accurate_in_the_tails() {
    for x in [0.1, 1.0, 2.5, 5.0, 8.0] {
        assert_close(normal::cdf(x) + normal::cdf(-x), 1.0, 1e-15, "symmetry");
    }
    // A naive 0.5 * (1 + erf) would return exactly 0 here.
    assert_relative(normal::cdf(-10.0), 7.619853024160527e-24, 1e-12, "cdf(-10)");
}

// Check 2

#[test]
fn m0_08_inverse_cdf_round_trips() {
    let mut x = -5.0;
    while x <= 5.0 {
        assert_close(
            normal::inv_cdf(normal::cdf(x)),
            x,
            1e-9,
            &format!("x = {x}"),
        );
        x += 0.25;
    }
}

#[test]
fn m0_08_inverse_cdf_known_values_and_limits() {
    assert_close(normal::inv_cdf(0.5), 0.0, 1e-15, "median");
    assert_close(normal::inv_cdf(0.975), 1.959963984540054, 1e-12, "97.5%");
    assert_close(
        normal::inv_cdf(0.15865525393145713),
        -1.0,
        1e-12,
        "-1 sigma",
    );
    assert_eq!(normal::inv_cdf(0.0), f64::NEG_INFINITY);
    assert_eq!(normal::inv_cdf(1.0), f64::INFINITY);
    assert!(normal::inv_cdf(f64::NAN).is_nan());
    assert!(normal::inv_cdf(1e-300).is_finite());
}

// Check 3: spot 100, strike 100, rate 0.05, no carry, vol 0.2, one year.

const REFERENCE: Market = Market {
    spot: 100.0,
    rate: 0.05,
    carry_yield: 0.0,
};

#[test]
fn m0_08_black_scholes_anchor() {
    let tolerance = 1e-10;
    let call = black::greeks(Call, &REFERENCE, 100.0, 0.2, 1.0);
    let put = black::greeks(Put, &REFERENCE, 100.0, 0.2, 1.0);
    let value = |right| black::price(right, &REFERENCE, 100.0, 0.2, 1.0);

    assert_close(value(Call), 10.450583572186, tolerance, "call");
    assert_close(value(Put), 5.573526022257, tolerance, "put");
    assert_close(call.delta, 0.636830651176, tolerance, "call delta");
    assert_close(put.delta, -0.363169348824, tolerance, "put delta");
    assert_close(call.gamma, 0.018762017346, tolerance, "gamma");
    assert_close(put.gamma, call.gamma, 1e-15, "gamma is the same for both");
    assert_close(call.vega, 37.524034691694, tolerance, "vega");
    assert_close(put.vega, call.vega, 1e-13, "vega is the same for both");
    assert_close(call.theta, -6.414027546438, tolerance, "call theta");
    assert_close(put.theta, -1.657880423935, tolerance, "put theta");
    assert_close(call.rho, 53.232481545376, tolerance, "call rho");
    assert_close(put.rho, -41.890460904695, tolerance, "put rho");
}

#[test]
fn m0_08_black_scholes_agrees_with_the_generated_anchors() {
    let a = anchors();
    let tolerance = 1e-10;
    let call = black::greeks(Call, &REFERENCE, 100.0, 0.2, 1.0);
    let put = black::greeks(Put, &REFERENCE, 100.0, 0.2, 1.0);
    let cases = [
        ("call", black::price(Call, &REFERENCE, 100.0, 0.2, 1.0)),
        ("put", black::price(Put, &REFERENCE, 100.0, 0.2, 1.0)),
        ("call_delta", call.delta),
        ("put_delta", put.delta),
        ("gamma", call.gamma),
        ("vega", call.vega),
        ("call_theta", call.theta),
        ("put_theta", put.theta),
        ("call_rho", call.rho),
        ("put_rho", put.rho),
    ];
    for (name, actual) in cases {
        let expected = a.number(&format!("black_scholes.{name}"));
        assert_close(actual, expected, tolerance, name);
    }
}

#[test]
fn m0_08_fixture_entry_prices_match_the_generator() {
    // F4's two legs, priced on F3's market.
    let a = anchors();
    let uvxy = Market {
        spot: 23.41,
        rate: 0.04,
        carry_yield: 0.0,
    };
    let dec = black::price(Call, &uvxy, 25.0, 1.0, 21.0 / 365.0);
    let jan = black::price(Call, &uvxy, 30.0, 1.0, 49.0 / 365.0);
    assert_close(dec, a.number("f4.entry_dec_25_call"), 1e-11, "Dec 25 call");
    assert_close(jan, a.number("f4.entry_jan_30_call"), 1e-11, "Jan 30 call");
    assert_close(
        (3.0 * jan - 2.0 * dec) * 100.0,
        a.number("f4.net_debit"),
        1e-9,
        "net debit",
    );
    assert_close(
        uvxy.forward(21.0 / 365.0),
        a.number("f3.forward_dec"),
        1e-11,
        "forward",
    );
}

// Checks 4 and 5: properties over generated markets.

#[derive(Debug, Clone, Copy)]
struct Case {
    forward: f64,
    vol: f64,
    years: f64,
    discount: f64,
    /// Strike divided by forward.
    moneyness: f64,
}

fn any_case() -> impl Strategy<Value = Case> {
    (
        1.0..500.0f64,
        0.01..5.0f64,
        (1.0 / 365.0)..3.0f64,
        0.8..1.0f64,
        0.2..5.0f64,
    )
        .prop_map(|(forward, vol, years, discount, moneyness)| Case {
            forward,
            vol,
            years,
            discount,
            moneyness,
        })
}

#[test]
fn m0_08_property_put_call_parity() {
    let mut runner = TestRunner::deterministic();
    runner
        .run(&any_case(), |c| {
            let strike = c.forward * c.moneyness;
            let call = black76(Call, c.forward, strike, c.vol, c.years, c.discount);
            let put = black76(Put, c.forward, strike, c.vol, c.years, c.discount);
            let parity = c.discount * (c.forward - strike);
            let tolerance = 1e-10 * c.forward.max(1.0);
            prop_assert!(
                (call - put - parity).abs() < tolerance,
                "C - P = {}, DF(F - K) = {parity}",
                call - put
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn m0_08_property_bounds_monotonicity_and_convexity_in_strike() {
    let mut runner = TestRunner::deterministic();
    runner
        .run(&any_case(), |c| {
            let tolerance = 1e-10 * c.forward.max(1.0);
            // A ladder of strikes from 0.2 to 5 times the forward.
            let ladder: Vec<f64> = (0..=48)
                .map(|i| c.forward * (0.2 + 0.1 * i as f64))
                .collect();
            let calls: Vec<f64> = ladder
                .iter()
                .map(|&k| black76(Call, c.forward, k, c.vol, c.years, c.discount))
                .collect();

            for (&strike, &call) in ladder.iter().zip(&calls) {
                let lower = (c.discount * (c.forward - strike)).max(0.0);
                let upper = c.discount * c.forward;
                prop_assert!(call >= lower - tolerance, "below intrinsic at {strike}");
                prop_assert!(call <= upper + tolerance, "above the forward at {strike}");
            }
            for pair in calls.windows(2) {
                prop_assert!(pair[1] <= pair[0] + tolerance, "call rose with strike");
            }
            for triple in calls.windows(3) {
                let butterfly = triple[0] - 2.0 * triple[1] + triple[2];
                prop_assert!(butterfly >= -tolerance, "negative butterfly {butterfly}");
            }
            Ok(())
        })
        .unwrap();
}

// Check 6

fn finite_difference_greeks(right: Right, m: &Market, k: f64, vol: f64, t: f64) -> black::Greeks {
    let value = |spot: f64, vol: f64, t: f64, rate: f64| {
        let market = Market { spot, rate, ..*m };
        black::price(right, &market, k, vol, t)
    };
    let (ds, dv, dt, dr) = (m.spot * 1e-4, 1e-5, 1e-6, 1e-6);
    let mid = value(m.spot, vol, t, m.rate);
    black::Greeks {
        delta: (value(m.spot + ds, vol, t, m.rate) - value(m.spot - ds, vol, t, m.rate))
            / (2.0 * ds),
        gamma: (value(m.spot + ds, vol, t, m.rate) - 2.0 * mid
            + value(m.spot - ds, vol, t, m.rate))
            / (ds * ds),
        vega: (value(m.spot, vol + dv, t, m.rate) - value(m.spot, vol - dv, t, m.rate))
            / (2.0 * dv),
        // Theta is the change as time passes, so as time to expiry falls.
        theta: -(value(m.spot, vol, t + dt, m.rate) - value(m.spot, vol, t - dt, m.rate))
            / (2.0 * dt),
        rho: (value(m.spot, vol, t, m.rate + dr) - value(m.spot, vol, t, m.rate - dr)) / (2.0 * dr),
    }
}

#[test]
fn m0_08_analytic_greeks_match_finite_differences() {
    let markets = [
        REFERENCE,
        // F3's market.
        Market {
            spot: 23.41,
            rate: 0.04,
            carry_yield: 0.0,
        },
        // A hard-to-borrow name: carry well above the rate.
        Market {
            spot: 23.41,
            rate: 0.04,
            carry_yield: 0.30,
        },
    ];
    for market in markets {
        for moneyness in [0.8, 1.0, 1.25] {
            for (vol, years) in [(0.2, 1.0), (1.0, 49.0 / 365.0), (0.6, 0.25)] {
                for right in [Call, Put] {
                    let strike = market.spot * moneyness;
                    let exact = black::greeks(right, &market, strike, vol, years);
                    let bumped = finite_difference_greeks(right, &market, strike, vol, years);
                    let what = format!("{right:?} K/S {moneyness} vol {vol} T {years} {market:?}");
                    assert_relative(exact.delta, bumped.delta, 1e-6, &format!("delta, {what}"));
                    assert_relative(exact.vega, bumped.vega, 1e-6, &format!("vega, {what}"));
                    assert_relative(exact.theta, bumped.theta, 1e-6, &format!("theta, {what}"));
                    assert_relative(exact.gamma, bumped.gamma, 1e-5, &format!("gamma, {what}"));
                    assert_relative(exact.rho, bumped.rho, 1e-6, &format!("rho, {what}"));
                }
            }
        }
    }
}

// Check 7

#[test]
fn m0_08_no_time_left_returns_intrinsic() {
    for years in [0.0, -1.0] {
        assert_eq!(black::price(Call, &REFERENCE, 90.0, 0.2, years), 10.0);
        assert_eq!(black::price(Call, &REFERENCE, 110.0, 0.2, years), 0.0);
        assert_eq!(black::price(Put, &REFERENCE, 110.0, 0.2, years), 10.0);
        assert_eq!(black::price(Put, &REFERENCE, 90.0, 0.2, years), 0.0);
    }
    assert_eq!(black76(Call, 100.0, 90.0, 0.2, 0.0, 1.0), 10.0);
}

#[test]
fn m0_08_no_volatility_returns_discounted_intrinsic_on_the_forward() {
    let forward = REFERENCE.forward(1.0);
    let discount = REFERENCE.discount(1.0);
    assert_close(
        black::price(Call, &REFERENCE, 100.0, 0.0, 1.0),
        discount * (forward - 100.0),
        1e-12,
        "call, forward above strike",
    );
    assert_eq!(black::price(Put, &REFERENCE, 100.0, 0.0, 1.0), 0.0);
    assert_close(
        black::price(Put, &REFERENCE, 110.0, 0.0, 1.0),
        discount * (110.0 - forward),
        1e-12,
        "put, forward below strike",
    );
}

#[test]
fn m0_08_degenerate_greeks_are_finite() {
    for (vol, years) in [(0.2, 0.0), (0.0, 1.0)] {
        for right in [Call, Put] {
            for strike in [90.0, 110.0] {
                let g = black::greeks(right, &REFERENCE, strike, vol, years);
                for value in [g.delta, g.gamma, g.vega, g.theta, g.rho] {
                    assert!(value.is_finite(), "{right:?} {strike} {vol} {years}: {g:?}");
                }
                assert!(g.delta.abs() <= 1.0);
                assert_eq!((g.gamma, g.vega), (0.0, 0.0));
            }
        }
    }
    assert_eq!(black::greeks(Call, &REFERENCE, 90.0, 0.2, 0.0).delta, 1.0);
    assert_eq!(black::greeks(Put, &REFERENCE, 110.0, 0.2, 0.0).delta, -1.0);
    assert_eq!(black::greeks(Call, &REFERENCE, 110.0, 0.2, 0.0).delta, 0.0);
}

#[test]
fn m0_08_extreme_moneyness_stays_finite_and_within_bounds() {
    for moneyness in [0.001, 1000.0] {
        for (vol, years) in [
            (0.2, 1.0),
            (1.0, 21.0 / 365.0),
            (5.0, 3.0),
            (0.01, 1.0 / 365.0),
        ] {
            let strike = 100.0 * moneyness;
            for right in [Call, Put] {
                let value = black76(right, 100.0, strike, vol, years, 0.95);
                assert!(
                    value.is_finite(),
                    "{right:?} K/F {moneyness} vol {vol} T {years}"
                );
                assert!(value >= 0.0);
                let market = Market {
                    spot: 100.0,
                    rate: 0.05,
                    carry_yield: 0.0,
                };
                let g = black::greeks(right, &market, strike, vol, years);
                for sensitivity in [g.delta, g.gamma, g.vega, g.theta, g.rho] {
                    assert!(sensitivity.is_finite(), "{right:?} K/F {moneyness}: {g:?}");
                }
            }
        }
    }
}
