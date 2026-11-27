//! Plan unit M0-12: baseline statistics (L0). Check numbers refer to
//! docs/PLAN.md.

use vega_analytics::payoff::ExpiryPayoff;
use vega_analytics::pricer::BlackScholes;
use vega_analytics::profile::{FlatMarket, RiskProfile};
use vega_analytics::stats::{
    ExpectedMove, Lognormal, LognormalError, NO_ATM_QUOTE, NO_STRANGLE_QUOTE, NO_SUCH_EXPIRY,
    expected_move, pop_at_expiry, probability_of_profit,
};
use vega_domain::Right::{Call, Put};
use vega_domain::{
    ChainEntry, ChainSnapshot, Decimal, Expiry, Money, NaiveDate, Price, Quote, Right, Stat,
    Strategy, Strike, TimeDelta,
};
use vega_quant::normal;
use vega_testkit::fixtures::{anchors, uvxy_chain};
use vega_testkit::strategies::{dec_expiry, f1, f2, jan_expiry, leg};

const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

/// L0 for F1 and F2: forward 100 (r = q = 0), σ 0.20, 30 days.
fn test_l0() -> Lognormal {
    Lognormal::new(100.0, 0.20, 30.0 / 365.0).unwrap()
}

/// L0 for F3's December expiry.
fn uvxy_dec_l0() -> Lognormal {
    let forward = anchors().number("f3.forward_dec");
    Lognormal::new(forward, 1.00, 21.0 / 365.0).unwrap()
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: got {actual}, expected {expected} (±{tolerance})"
    );
}

fn strike(text: &str) -> Strike {
    Strike::parse(text).unwrap()
}

// Check 1

#[test]
fn m0_12_probability_of_profit() {
    let anchors = anchors();
    let condor = ExpiryPayoff::new(&f1(), money("-150")).unwrap();
    let pop = pop_at_expiry(&condor, &test_l0());
    assert_close(pop, 0.743703, 1e-6, "F1 POP");
    assert_close(
        pop,
        anchors.number("f1.pop_l0"),
        1e-12,
        "F1 POP against the golden",
    );

    let straddle = ExpiryPayoff::new(&f2(), money("800")).unwrap();
    let pop = pop_at_expiry(&straddle, &test_l0());
    assert_close(pop, 0.162204, 1e-6, "F2 POP");
    assert_close(
        pop,
        anchors.number("f2.pop_l0"),
        1e-12,
        "F2 POP against the golden",
    );
}

#[test]
fn m0_12_pop_edges() {
    let l0 = test_l0();
    // A call held for nothing: zero up to the strike, profit above it.
    let free_call = Strategy::new([leg("TEST", dec_expiry(), "100", Call, 1)]).unwrap();
    let payoff = ExpiryPayoff::new(&free_call, Money::ZERO).unwrap();
    assert_close(
        pop_at_expiry(&payoff, &l0),
        l0.prob_above(100.0),
        1e-15,
        "zero is not profit",
    );

    // No breakevens: one sign everywhere.
    assert_eq!(probability_of_profit(&[], |_| 5.0, &l0), 1.0);
    assert_eq!(probability_of_profit(&[], |_| -5.0, &l0), 0.0);

    // A short put sold for 2.00 on a 50 strike profits everywhere above 48.
    let short_put = Strategy::new([leg("TEST", dec_expiry(), "50", Put, -1)]).unwrap();
    let payoff = ExpiryPayoff::new(&short_put, money("-200")).unwrap();
    assert_close(
        pop_at_expiry(&payoff, &l0),
        l0.prob_above(48.0),
        1e-15,
        "short put",
    );
}

// Check 2

#[test]
fn m0_12_percentile_lines() {
    let anchors = anchors();
    let l0 = test_l0();
    let (low, high) = l0.sigma_lines();
    assert_close(low, 94.2724, 1e-4, "15.87th percentile");
    assert_close(high, 105.7275, 1e-4, "84.13th percentile");
    assert_close(l0.median(), 99.8358, 1e-4, "median");
    assert_close(
        low,
        anchors.number("f1.percentile_15_87"),
        1e-9,
        "low against the golden",
    );
    assert_close(
        high,
        anchors.number("f1.percentile_84_13"),
        1e-9,
        "high against the golden",
    );
    assert_close(
        l0.median(),
        anchors.number("f1.percentile_50"),
        1e-9,
        "median against the golden",
    );

    // The lines are the quantiles at the normal's ±1 probabilities.
    assert_close(l0.quantile(normal::cdf(-1.0)), low, 1e-9, "quantile below");
    assert_close(l0.quantile(normal::cdf(1.0)), high, 1e-9, "quantile above");
    assert_close(l0.quantile(0.5), l0.median(), 1e-12, "quantile at one half");
}

#[test]
fn m0_12_lognormal_rejects_bad_inputs() {
    assert_eq!(
        Lognormal::new(0.0, 0.2, 1.0),
        Err(LognormalError::InvalidForward)
    );
    assert_eq!(
        Lognormal::new(f64::NAN, 0.2, 1.0),
        Err(LognormalError::InvalidForward)
    );
    assert_eq!(
        Lognormal::new(100.0, 0.0, 1.0),
        Err(LognormalError::NoSpread)
    );
    assert_eq!(
        Lognormal::new(100.0, 0.2, 0.0),
        Err(LognormalError::NoSpread)
    );
    let l0 = test_l0();
    assert_eq!(l0.prob_below(0.0), 0.0);
    assert_eq!(l0.prob_above(-1.0), 1.0);
    assert_close(
        l0.prob_below(97.0) + l0.prob_above(97.0),
        1.0,
        1e-15,
        "the two sides sum to 1",
    );
}

// Check 3

#[test]
fn m0_12_iron_condor_greeks() {
    let anchors = anchors();
    let market = FlatMarket {
        as_of: NaiveDate::from_ymd_opt(2026, 11, 18).unwrap(),
        rate: 0.0,
        carry_yield: 0.0,
        vol: 0.20,
    };
    let profile = RiskProfile::new(&f1(), money("-150"), market, BlackScholes).unwrap();
    let greeks = profile.at(market.as_of).unwrap().greeks_at(100.0);

    let table = [
        (greeks.delta_shares, -0.7360, "delta_shares"),
        (
            greeks.gamma_shares_per_dollar,
            -6.4534,
            "gamma_shares_per_dollar",
        ),
        (greeks.vega_per_point, -10.6084, "vega_dollars_per_point"),
        (greeks.theta_per_day, 3.5361, "theta_dollars_per_day"),
    ];
    for (actual, rounded, name) in table {
        assert_close(actual, rounded, 1e-4, name);
        let golden = anchors.number(&format!("f1.greeks.{name}"));
        assert_close(actual, golden, 1e-9, &format!("{name} against the golden"));
    }
}

#[test]
fn m0_12_greeks_at_expiry_are_intrinsic_slopes() {
    let market = FlatMarket {
        as_of: NaiveDate::from_ymd_opt(2026, 11, 18).unwrap(),
        rate: 0.0,
        carry_yield: 0.0,
        vol: 0.20,
    };
    let profile = RiskProfile::new(&f1(), money("-150"), market, BlackScholes).unwrap();
    let expiry = profile.at(dec_expiry().date()).unwrap();
    // At 92 the long 90 put is worthless and the short 95 put is in the
    // money, so the position gains $100 per $1 rise: delta +100.
    assert_eq!(expiry.greeks_at(92.0).delta_shares, 100.0);
    assert_eq!(expiry.greeks_at(100.0).delta_shares, 0.0);
    assert_eq!(expiry.greeks_at(107.0).delta_shares, -100.0);
    assert_eq!(expiry.greeks_at(120.0).delta_shares, 0.0);
    assert_eq!(expiry.greeks_at(120.0).gamma_shares_per_dollar, 0.0);
}

// Check 4

#[test]
fn m0_12_uvxy_expected_move_and_lines() {
    let anchors = anchors();
    let chain = uvxy_chain().snapshot;
    let Stat::Value(ExpectedMove { atm_strike, amount }) =
        expected_move(&chain, dec_expiry(), STALE_AFTER)
    else {
        panic!("the F3 chain has every quote it needs");
    };
    assert_eq!(atm_strike, strike("23"));
    assert_close(amount.as_f64(), 3.991924, 1e-5, "expected move");
    assert_close(
        amount.as_f64(),
        anchors.number("f3.expected_move"),
        1e-5,
        "against the golden",
    );

    let (low, high) = uvxy_dec_l0().sigma_lines();
    assert_close(low, 17.9364, 1e-4, "15.87th percentile");
    assert_close(high, 28.9787, 1e-4, "84.13th percentile");
}

// Check 5

#[test]
fn m0_12_pop_is_deterministic() {
    let condor = ExpiryPayoff::new(&f1(), money("-150")).unwrap();
    let first = pop_at_expiry(&condor, &test_l0());
    let second = pop_at_expiry(&condor, &test_l0());
    assert_eq!(first.to_bits(), second.to_bits());
}

// Check 6

/// F3 with one quote replaced.
fn uvxy_with(
    expiry: Expiry,
    at: &str,
    right: Right,
    quote: impl Fn(Quote) -> Quote,
) -> ChainSnapshot {
    let chain = uvxy_chain().snapshot;
    let entries: Vec<ChainEntry> = chain
        .slices()
        .iter()
        .flat_map(|slice| slice.calls().rows().chain(slice.puts().rows()))
        .map(|row| {
            let c = row.contract;
            let target = c.expiry == expiry && c.strike == strike(at) && c.right == right;
            ChainEntry {
                contract: c.clone(),
                quote: if target { quote(row.quote) } else { row.quote },
            }
        })
        .collect();
    ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of(),
        chain.spot(),
        entries,
    )
    .unwrap()
}

fn reason(stat: Stat<ExpectedMove>) -> String {
    stat.reason().expect("unavailable").code().to_string()
}

#[test]
fn m0_12_no_atm_quote() {
    let one_sided = uvxy_with(dec_expiry(), "23", Call, |q| {
        Quote::new(Decimal::ZERO, q.ask().value(), q.at()).unwrap()
    });
    assert_eq!(
        reason(expected_move(&one_sided, dec_expiry(), STALE_AFTER)),
        NO_ATM_QUOTE
    );

    let stale = uvxy_with(dec_expiry(), "23", Put, |q| {
        Quote::new(
            q.bid().value(),
            q.ask().value(),
            q.at() - TimeDelta::hours(1),
        )
        .unwrap()
    });
    assert_eq!(
        reason(expected_move(&stale, dec_expiry(), STALE_AFTER)),
        NO_ATM_QUOTE
    );

    // A quote far from the money does not matter; one in a strangle does.
    let far = uvxy_with(dec_expiry(), "45", Call, |q| {
        Quote::new(Decimal::ZERO, q.ask().value(), q.at()).unwrap()
    });
    assert!(expected_move(&far, dec_expiry(), STALE_AFTER).is_available());
    // Crossed: bid and ask swapped on the second strangle's put.
    let wing = uvxy_with(dec_expiry(), "21", Put, |q| {
        Quote::new(q.ask().value(), q.bid().value(), q.at()).unwrap()
    });
    assert_eq!(
        reason(expected_move(&wing, dec_expiry(), STALE_AFTER)),
        NO_STRANGLE_QUOTE
    );
}

#[test]
fn m0_12_expected_move_other_unavailable_cases() {
    let chain = uvxy_chain().snapshot;
    let missing = Expiry::from_ymd(2027, 2, 19).unwrap();
    assert_eq!(
        reason(expected_move(&chain, missing, STALE_AFTER)),
        NO_SUCH_EXPIRY
    );
    // The January expiry has quotes too, and its own ATM strike.
    let jan = expected_move(&chain, jan_expiry(), STALE_AFTER);
    assert_eq!(jan.value().map(|m| m.atm_strike), Some(strike("23")));

    // Only two strikes listed: no room for strangles.
    let narrow: Vec<ChainEntry> = chain
        .slice(dec_expiry())
        .unwrap()
        .calls()
        .rows()
        .chain(chain.slice(dec_expiry()).unwrap().puts().rows())
        .filter(|row| [strike("23"), strike("24")].contains(&row.contract.strike))
        .map(|row| ChainEntry {
            contract: row.contract.clone(),
            quote: row.quote,
        })
        .collect();
    let narrow = ChainSnapshot::new(
        chain.underlying().clone(),
        chain.as_of(),
        Price::parse("23.41").unwrap(),
        narrow,
    )
    .unwrap();
    assert_eq!(
        reason(expected_move(&narrow, dec_expiry(), STALE_AFTER)),
        NO_STRANGLE_QUOTE
    );
}
