//! Plan unit M5-01: the scenario grid. Check numbers refer to
//! docs/PLAN.md; the golden is `m5_01` in `fixtures/goldens/anchors.json`.
//!
//! F4 today on F3: flat 1.00 vols read sticky strike, r = 0.04, q = 0.

use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{Horizon, MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_analytics::scenario::{ScenarioAxes, ScenarioGrid, scenario_grid};
use vega_domain::{Decimal, Money, NaiveDate, Strategy};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::f4;

const SPOT: f64 = 23.41;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

/// `body` on F4 (or `strategy`) today, entered at the model debit.
fn with_today<R>(strategy: &Strategy, body: impl FnOnce(&Horizon<'_, BlackScholes>) -> R) -> R {
    let rates = RateCurve::flat(0.04).unwrap();
    let vols = VolFn {
        today: today(),
        spot: SPOT,
        vol: |_: f64, _: f64| 1.00,
    };
    let market = SurfaceMarket {
        rates: &rates,
        carry: &CarryCurve::flat(0.0),
        vols: &vols,
        dynamics: &StickyStrike,
    };
    let debit = Money::new(Decimal::try_from(anchors().number("f4.net_debit")).unwrap());
    let profile = MultiExpiryProfile::new(strategy, debit, market, BlackScholes).unwrap();
    body(&profile.at(today()).unwrap())
}

fn f4_grid() -> ScenarioGrid {
    with_today(&f4(), |h| scenario_grid(h, SPOT, ScenarioAxes::standard()))
}

// Check 1

#[test]
fn m5_01_the_zero_shock_cell_is_the_current_value() {
    let grid = f4_grid();
    let zero = grid.cell(0.0, 0.0).expect("both axes hold zero");
    assert_eq!(zero, grid.current);
    // The current value is what the position is worth now: entered at the
    // model debit, its profit and loss is nil.
    let debit = anchors().number("f4.net_debit");
    assert!((grid.current - debit).abs() < 1e-9, "{}", grid.current);
    assert_eq!(grid.change(1, 4), 0.0);
}

// Check 2

#[test]
fn m5_01_f4_grid_equals_the_golden() {
    let a = anchors();
    let grid = f4_grid();
    assert_eq!(grid.axes.spot_moves, a.numbers("m5_01.spot_moves"));
    assert_eq!(grid.axes.iv_shocks, a.numbers("m5_01.iv_shocks"));
    for (got, want) in grid.spots.iter().zip(a.numbers("m5_01.spots")) {
        assert!((got - want).abs() < 1e-9, "spot {got} vs {want}");
    }
    for (row, name) in ["iv_minus_15", "iv_0", "iv_plus_15"].iter().enumerate() {
        let want = a.numbers(&format!("m5_01.values.{name}"));
        assert_eq!(grid.values[row].len(), want.len());
        for (j, (got, want)) in grid.values[row].iter().zip(&want).enumerate() {
            assert!(
                (got - want).abs() <= 1e-6,
                "{name}, spot {}: {got} vs {want}",
                grid.spots[j]
            );
        }
    }
}

// Check 3

#[test]
fn m5_01_a_15_point_shock_is_about_15_tenor_weighted_vegas() {
    let grid = f4_grid();
    let change = grid.cell(0.0, 0.15).unwrap() - grid.current;
    let twv = anchors().number("f4.greeks_today.tenor_weighted_vega");
    let expected = 15.0 * twv;
    let off = (change - expected).abs() / expected.abs();
    assert!(
        off < 0.15,
        "{change} vs {expected} ({:.1}% off)",
        off * 100.0
    );
    // The shock moves the front month more: scaled at √(30/21) against
    // √(30/49), not one parallel shift.
    let parallel = with_today(&f4(), |h| h.shifted(0.15).value_at(SPOT)) - grid.current;
    assert!(
        (change - parallel).abs() > 1.0,
        "{change} vs parallel {parallel}"
    );
}
