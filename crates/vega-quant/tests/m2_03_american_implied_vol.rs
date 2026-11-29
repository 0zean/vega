//! Plan unit M2-03: American implied volatility. Check numbers refer to
//! docs/PLAN.md. The grid is the QuantLib grid of M2-02.

use serde_json::Value;
use vega_domain::Right::{self, Call, Put};
use vega_domain::{QuoteQuality, TimeDelta};
use vega_quant::american::{self, MAX_IV_EVALUATIONS};
use vega_quant::black::{self, Market};
use vega_quant::implied_vol::ImpliedVolError;
use vega_testkit::fixtures::uvxy_chain;

const STEPS: u32 = 201;

struct Case {
    right: Right,
    market: Market,
    strike: f64,
    vol: f64,
    years: f64,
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
                market: Market {
                    spot: f("spot"),
                    rate: f("rate"),
                    carry_yield: f("carry_yield"),
                },
                strike: f("strike"),
                vol: f("vol"),
                years: f("days") / 365.0,
            }
        })
        .collect()
}

// Check 1

#[test]
fn m2_03_round_trip_on_the_quantlib_grid() {
    let mut checked = 0;
    let mut worst_evaluations = 0;
    for c in grid() {
        let greeks = american::greeks(c.right, &c.market, c.strike, c.vol, c.years, STEPS);
        if greeks.vega < 0.05 {
            continue;
        }
        let price = american::value(c.right, &c.market, c.strike, c.vol, c.years, STEPS);
        let tag = format!(
            "{:?} S={} K={} r={} q={} vol={} T={:.4} price={price}",
            c.right, c.market.spot, c.strike, c.market.rate, c.market.carry_yield, c.vol, c.years
        );
        let solution = american::implied_vol(c.right, price, &c.market, c.strike, c.years, STEPS)
            .unwrap_or_else(|e| panic!("{tag}: {e}"));
        assert!(
            (solution.vol - c.vol).abs() <= 1e-5,
            "{tag}: recovered {}",
            solution.vol
        );
        assert!(solution.evaluations <= MAX_IV_EVALUATIONS + 8, "{tag}");
        worst_evaluations = worst_evaluations.max(solution.evaluations);
        checked += 1;
    }
    eprintln!("m2_03: {checked} grid cases recovered, at most {worst_evaluations} valuations each");
    assert!(checked >= 50, "only {checked} of 60 cases have vega ≥ 0.05");
}

// Check 2

#[test]
fn m2_03_a_put_priced_at_intrinsic_has_no_time_value() {
    let market = Market {
        spot: 100.0,
        rate: 0.05,
        carry_yield: 0.0,
    };
    for strike in [100.0, 110.0, 130.0] {
        assert_eq!(
            american::implied_vol(
                Put,
                strike - 100.0_f64.min(strike),
                &market,
                strike,
                0.5,
                STEPS
            )
            .map(|s| s.vol),
            Err(ImpliedVolError::NoTimeValue),
            "K={strike}"
        );
    }
    assert_eq!(
        american::implied_vol(Put, 9.0, &market, 110.0, 0.5, STEPS).map(|s| s.vol),
        Err(ImpliedVolError::BelowIntrinsic)
    );
    assert_eq!(
        american::implied_vol(Put, 110.0, &market, 110.0, 0.5, STEPS).map(|s| s.vol),
        Err(ImpliedVolError::AboveUpperBound)
    );
    assert_eq!(
        american::implied_vol(Call, 100.0, &market, 90.0, 0.5, STEPS).map(|s| s.vol),
        Err(ImpliedVolError::AboveUpperBound)
    );
    assert_eq!(
        american::implied_vol(Put, 5.0, &market, 100.0, 0.0, STEPS).map(|s| s.vol),
        Err(ImpliedVolError::Expired)
    );
}

// Check 3

#[test]
fn m2_03_f3_calls_invert_to_the_chain_vol_and_european_put_mids_below_it() {
    let chain = uvxy_chain();
    let snapshot = &chain.snapshot;
    let as_of = snapshot.as_of();
    let market = Market {
        spot: snapshot.spot().as_f64(),
        rate: chain.model.rate,
        carry_yield: chain.model.carry_yield,
    };
    assert_eq!(chain.model.volatility, 1.0);
    let (mut calls, mut puts, mut below_intrinsic) = (0, 0, 0);
    let mut worst_call = 0.0_f64;
    for slice in snapshot.slices() {
        let years = slice.expiry().year_fraction(as_of.date_naive());
        for right in [Call, Put] {
            // The shortfall below 1.00 of the last put, by ascending strike.
            let mut last_shortfall = 0.0;
            for row in slice.side(right).rows() {
                if row.quote.quality(as_of, TimeDelta::seconds(30)) != QuoteQuality::TwoSided {
                    continue;
                }
                let strike = row.contract.strike.as_f64();
                if black::greeks(right, &market, strike, 1.0, years).vega < 0.5 {
                    continue;
                }
                let tag = format!("{right:?} {} {strike}", slice.expiry());
                let mid = row.quote.mid().as_f64();
                let found = american::implied_vol(right, mid, &market, strike, years, STEPS);
                match right {
                    Call => {
                        let vol = found.unwrap_or_else(|e| panic!("{tag}: {e}")).vol;
                        worst_call = worst_call.max((vol - 1.0).abs());
                        calls += 1;
                    }
                    Put if mid < strike - market.spot => {
                        assert_eq!(
                            found.map(|s| s.vol),
                            Err(ImpliedVolError::BelowIntrinsic),
                            "{tag}"
                        );
                        below_intrinsic += 1;
                    }
                    Put => {
                        let vol = found.unwrap_or_else(|e| panic!("{tag}: {e}")).vol;
                        assert!(vol < 1.0, "{tag}: {vol}");
                        let back = american::value(Put, &market, strike, vol, years, STEPS);
                        assert!((back - mid).abs() <= 1e-8, "{tag}: {back} vs mid {mid}");
                        let shortfall = 1.0 - vol;
                        assert!(shortfall > last_shortfall, "{tag}: {shortfall}");
                        last_shortfall = shortfall;
                        puts += 1;
                    }
                }
            }
        }
    }
    eprintln!(
        "m2_03: {calls} F3 calls invert within {worst_call:.1e} of 1.00; {puts} puts below it; {below_intrinsic} below intrinsic"
    );
    assert!(worst_call <= 1e-3, "a call missed by {worst_call}");
    assert!(calls >= 30 && puts >= 30, "{calls} calls, {puts} puts");
    assert_eq!(below_intrinsic, 7, "the Jan 44 to 50 puts");
}
