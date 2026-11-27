//! Plan unit M0-11: spot grid and single-expiry risk profile. Check numbers
//! refer to docs/PLAN.md.

use vega_analytics::grid::{GridError, SpotGrid};
use vega_analytics::payoff::ExpiryPayoff;
use vega_analytics::pricer::{BlackScholes, MarketPoint, OptionTerms, Pricer};
use vega_analytics::profile::{FlatMarket, ProfileError, RiskProfile};
use vega_domain::Right::{Call, Put};
use vega_domain::{Decimal, Instrument, Money, NaiveDate, Price, Quantity, Strategy, TimeDelta};
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{dec_expiry, f1, f2, f4, leg, symbol};

const SPOT: f64 = 100.0;
const VOL: f64 = 0.20;
const YEARS: f64 = 30.0 / 365.0;

/// F1 and F2's as-of date: 30 days before the 2026-12-18 expiry.
fn as_of() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 18).unwrap()
}

fn day(days: i64) -> NaiveDate {
    as_of() + TimeDelta::days(days)
}

fn market() -> FlatMarket {
    FlatMarket {
        as_of: as_of(),
        rate: 0.0,
        carry_yield: 0.0,
        vol: VOL,
    }
}

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn profile(strategy: &Strategy, cost: Money) -> RiskProfile<BlackScholes> {
    RiskProfile::new(strategy, cost, market(), BlackScholes).unwrap()
}

fn grid(strategy: &Strategy) -> SpotGrid {
    SpotGrid::for_strategy(strategy, SPOT, VOL, YEARS).unwrap()
}

/// F1 for its 1.50 credit, F2 for its 8.00 debit.
fn fixtures() -> [(Strategy, Money); 2] {
    [(f1(), money("-150")), (f2(), money("800"))]
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: got {actual}, expected {expected} (±{tolerance})"
    );
}

// Check 1

#[test]
fn m0_11_log_spaced_grid() {
    let grid = SpotGrid::log_spaced(SPOT, VOL, YEARS, 301, 3.5).unwrap();
    let points = grid.points();
    assert_eq!(points.len(), 301);
    assert_close(points[0], 81.8171, 1e-4, "first point");
    assert_close(points[300], 122.2238, 1e-4, "last point");
    assert_eq!(points[150], 100.0, "middle point is spot exactly");
    assert!(
        points.windows(2).all(|w| w[0] < w[1]),
        "strictly increasing"
    );

    // Even spacing in log price.
    let step = (points[1] / points[0]).ln();
    for w in points.windows(2) {
        assert_close((w[1] / w[0]).ln(), step, 1e-12, "log step");
    }
}

#[test]
fn m0_11_grid_rejects_bad_inputs() {
    let build =
        |spot, vol, years, points, width| SpotGrid::log_spaced(spot, vol, years, points, width);
    assert_eq!(
        build(SPOT, VOL, YEARS, 300, 3.5),
        Err(GridError::PointCount)
    );
    assert_eq!(build(SPOT, VOL, YEARS, 1, 3.5), Err(GridError::PointCount));
    assert_eq!(
        build(0.0, VOL, YEARS, 301, 3.5),
        Err(GridError::InvalidSpot)
    );
    assert_eq!(
        build(f64::NAN, VOL, YEARS, 301, 3.5),
        Err(GridError::InvalidSpot)
    );
    assert_eq!(build(SPOT, 0.0, YEARS, 301, 3.5), Err(GridError::NoWidth));
    assert_eq!(build(SPOT, VOL, 0.0, 301, 3.5), Err(GridError::NoWidth));
    assert_eq!(build(SPOT, VOL, YEARS, 301, -1.0), Err(GridError::NoWidth));
}

// Check 2

#[test]
fn m0_11_strikes_inserted_exactly() {
    let condor = grid(&f1());
    assert_eq!(condor.len(), 305);
    for strike in [90.0, 95.0, 105.0, 110.0] {
        assert!(condor.points().contains(&strike), "F1 grid lacks {strike}");
    }
    assert!(condor.points().windows(2).all(|w| w[0] < w[1]));

    let straddle = grid(&f2());
    assert_eq!(straddle.len(), 301, "F2's strike is the middle point");
    assert_eq!(straddle.points()[150], 100.0);
}

#[test]
fn m0_11_strikes_outside_the_grid_are_left_out() {
    let wide = Strategy::new([
        leg("TEST", dec_expiry(), "60", Put, 1),
        leg("TEST", dec_expiry(), "100", Call, 1),
        leg("TEST", dec_expiry(), "150", Call, -1),
    ])
    .unwrap();
    let grid = grid(&wide);
    assert_eq!(grid.len(), 301);
    assert_close(grid.points()[0], 81.8171, 1e-4, "range unchanged below");
    assert_close(grid.points()[300], 122.2238, 1e-4, "range unchanged above");
}

// Check 3

#[test]
fn m0_11_expiry_curve_equals_exact_payoff() {
    for (strategy, cost) in fixtures() {
        let exact = ExpiryPayoff::new(&strategy, cost).unwrap();
        let profile = profile(&strategy, cost);
        let curve = profile
            .at(dec_expiry().date())
            .unwrap()
            .curve(&grid(&strategy));
        for (&spot, &pnl) in curve.spots().iter().zip(curve.pnl()) {
            let expected = exact.pnl_at(Decimal::try_from(spot).unwrap()).as_f64();
            assert_close(pnl, expected, 1e-9, &format!("P&L at {spot}"));
        }
    }
}

// Check 4

#[test]
fn m0_11_iron_condor_today() {
    let anchors = anchors();
    let today = profile(&f1(), money("-150"));
    let pnl = today.at(as_of()).unwrap().pnl_at(SPOT);
    assert_close(pnl, 47.9424, 1e-4, "F1 P&L today at spot");
    assert_close(
        pnl,
        anchors.number("f1.pnl_today_at_spot"),
        1e-9,
        "against the golden",
    );
}

#[test]
fn m0_11_entry_at_model_price_is_flat_today() {
    let point = MarketPoint {
        spot: SPOT,
        rate: 0.0,
        carry_yield: 0.0,
        vol: VOL,
    };
    // Every leg entered at exactly the price the model gives it today.
    let priced = Strategy::new(f1().legs().iter().map(|leg| {
        let Instrument::Option(contract) = &leg.instrument else {
            unreachable!("F1 holds options only")
        };
        let terms = OptionTerms {
            right: contract.right,
            style: contract.style,
            strike: contract.strike.as_f64(),
            years: YEARS,
        };
        let value = BlackScholes.value(&terms, &point);
        leg.clone()
            .with_entry(Price::new(Decimal::try_from(value).unwrap()).unwrap())
    }))
    .unwrap();

    let cost = priced.entry_cost().expect("every leg is priced");
    assert_close(
        cost.as_f64(),
        -anchors().number("f1.model_credit_per_share") * 100.0,
        1e-9,
        "entry cost is the model credit",
    );
    let pnl = profile(&priced, cost).at(as_of()).unwrap().pnl_at(SPOT);
    assert_close(pnl, 0.0, 1e-9, "P&L today at spot");
}

#[test]
fn m0_11_entry_cost_needs_every_leg_priced() {
    let price = |text| Price::parse(text).unwrap();
    let legs = f1().legs().to_vec();
    let partly =
        Strategy::new([legs[0].clone().with_entry(price("1.00")), legs[1].clone()]).unwrap();
    assert_eq!(partly.entry_cost(), None);

    // +1 put 90 at 0.40 and -1 put 95 at 1.10: a 0.70 credit, $70.
    let spread = Strategy::new([
        legs[0].clone().with_entry(price("0.40")),
        legs[1].clone().with_entry(price("1.10")),
    ])
    .unwrap();
    assert_eq!(spread.entry_cost(), Some(money("-70")));
}

// Check 5

#[test]
fn m0_11_straddle_curves_match_goldens_and_converge() {
    let anchors = anchors();
    let strategy = f2();
    let grid = grid(&strategy);
    let golden_spots = anchors.numbers("f2.curves.spots");
    assert_eq!(grid.len(), golden_spots.len());
    for (&spot, &golden) in grid.points().iter().zip(&golden_spots) {
        assert_close(spot, golden, 1e-9, "grid point");
    }

    let profile = profile(&strategy, money("800"));
    let expiry = profile.at(day(30)).unwrap().curve(&grid);
    let mut previous_gap = f64::INFINITY;
    for days in [0, 15, 29, 30] {
        let curve = profile.at(day(days)).unwrap().curve(&grid);
        let golden = anchors.numbers(&format!("f2.curves.pnl_day_{days}"));
        assert_eq!(curve.pnl().len(), golden.len());
        for (i, (&pnl, &expected)) in curve.pnl().iter().zip(&golden).enumerate() {
            assert_close(pnl, expected, 1e-9, &format!("day {days}, point {i}"));
        }

        let gap = curve
            .pnl()
            .iter()
            .zip(expiry.pnl())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        assert!(
            gap < previous_gap,
            "day {days}: distance from expiry payoff {gap} did not shrink from {previous_gap}"
        );
        previous_gap = gap;
    }
    assert_eq!(previous_gap, 0.0, "the day-30 curve is the expiry payoff");
}

// Check 6

#[test]
fn m0_11_breakevens_on_expiry_curve_match_exact() {
    let call_back_ratio = Strategy::new([
        leg("TEST", dec_expiry(), "100", Call, -1),
        leg("TEST", dec_expiry(), "110", Call, 2),
    ])
    .unwrap();
    let cases = [
        (f1(), money("-150")),
        (f2(), money("800")),
        (call_back_ratio, money("-50")),
    ];
    for (strategy, cost) in cases {
        let exact: Vec<f64> = ExpiryPayoff::new(&strategy, cost)
            .unwrap()
            .breakevens()
            .iter()
            .map(|b| f64::try_from(*b).unwrap())
            .collect();
        let found = profile(&strategy, cost)
            .at(dec_expiry().date())
            .unwrap()
            .breakevens(&grid(&strategy));
        assert_eq!(found.len(), exact.len(), "{found:?} vs {exact:?}");
        for (f, e) in found.iter().zip(&exact) {
            assert_close(*f, *e, 1e-6, "breakeven");
        }
    }
}

#[test]
fn m0_11_breakevens_before_expiry_are_zeros() {
    let profile = profile(&f2(), money("800"));
    let today = profile.at(as_of()).unwrap();
    let found = today.breakevens(&grid(&f2()));
    assert_eq!(found.len(), 2, "{found:?}");
    for b in found {
        assert_close(today.pnl_at(b), 0.0, 1e-8, "P&L at a breakeven");
    }
}

// Boundaries of the profile

#[test]
fn m0_11_horizon_and_shape_errors() {
    let profile = profile(&f1(), money("-150"));
    assert_eq!(
        profile.at(day(-1)).err(),
        Some(ProfileError::HorizonBeforeAsOf)
    );
    assert_eq!(
        profile.at(day(31)).err(),
        Some(ProfileError::HorizonPastExpiry)
    );
    assert!(profile.at(day(30)).is_ok());

    let calendar = RiskProfile::new(&f4(), money("113.85"), market(), BlackScholes);
    assert_eq!(calendar.err(), Some(ProfileError::MultipleExpiries));

    let bad_vol = FlatMarket {
        vol: -0.1,
        ..market()
    };
    let rejected = RiskProfile::new(&f1(), money("-150"), bad_vol, BlackScholes);
    assert_eq!(rejected.err(), Some(ProfileError::InvalidMarket));
}

#[test]
fn m0_11_shares_are_worth_spot() {
    let covered_call = Strategy::new([
        vega_domain::Leg::shares(symbol("TEST"), Quantity::new(100).unwrap()),
        leg("TEST", dec_expiry(), "105", Call, -1),
    ])
    .unwrap();
    // Bought the shares at 100.00 and sold the call for 1.00: $9,900 paid.
    let profile = profile(&covered_call, money("9900"));
    let expiry = profile.at(dec_expiry().date()).unwrap();
    assert_close(expiry.pnl_at(95.0), -400.0, 1e-9, "below the strike");
    assert_close(expiry.pnl_at(120.0), 600.0, 1e-9, "capped above it");
}
