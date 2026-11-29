//! Plan unit M2-09: the multi-expiry risk profile and the IV band. Check
//! numbers refer to docs/PLAN.md; the F4 anchors are in
//! `fixtures/goldens/anchors.json`.
//!
//! F4 on F3: today's vols are a flat 1.00, read sticky strike; r = 0.04,
//! q = 0. With q = 0 the Black-Scholes pricer is Black-76 on the forward.

use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::grid::SpotGrid;
use vega_analytics::multi_expiry::{MultiExpiryProfile, SurfaceMarket, roll_forward};
use vega_analytics::payoff::Extreme;
use vega_analytics::pricer::{BlackScholes, LeisenReimer, Pricer};
use vega_analytics::profile::ProfileError;
use vega_domain::{
    Decimal, Instrument, Money, NaiveDate, Price, Quantity, Right, Strategy, TimeDelta,
};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{dec_expiry, f4, jan_expiry, leg};

const SPOT: f64 = 23.41;
const BAND: f64 = 0.15;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn front() -> NaiveDate {
    dec_expiry().date()
}

fn flat_vols() -> VolFn<fn(f64, f64) -> f64> {
    VolFn {
        today: today(),
        spot: SPOT,
        vol: |_, _| 1.00,
    }
}

fn debit() -> Money {
    Money::new(Decimal::try_from(anchors().number("f4.net_debit")).unwrap())
}

/// Runs `body` on F4's profile (or `strategy`'s) under `pricer`.
fn with_profile<P: Pricer, R>(
    strategy: &Strategy,
    pricer: P,
    body: impl FnOnce(&MultiExpiryProfile<'_, P>) -> R,
) -> R {
    let rates = RateCurve::flat(0.04).unwrap();
    let vols = flat_vols();
    let market = SurfaceMarket {
        rates: &rates,
        carry: &CarryCurve::flat(0.0),
        vols: &vols,
        dynamics: &StickyStrike,
    };
    let profile = MultiExpiryProfile::new(strategy, debit(), market, pricer).unwrap();
    body(&profile)
}

fn grid() -> SpotGrid {
    SpotGrid::for_strategy(&f4(), SPOT, 1.00, 21.0 / 365.0).unwrap()
}

fn column(vol: &str) -> Vec<(f64, f64)> {
    let a = anchors();
    a.numbers("f4.spots")
        .into_iter()
        .zip(a.numbers(&format!("f4.pnl_at_front_expiry.{vol}")))
        .collect()
}

fn assert_close(got: &[f64], want: &[f64], tolerance: f64, what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: {got:?} vs {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() <= tolerance, "{what}: {g} vs {w}");
    }
}

fn amount(m: Money) -> f64 {
    m.as_f64()
}

// Check 1

#[test]
fn m2_09_f4_front_expiry_pnl_at_the_table_spots() {
    let black = with_profile(&f4(), BlackScholes, |p| {
        let h = p.at(front()).unwrap();
        assert!(h.has_surviving_legs());
        for (spot, want) in column("vol_1_00") {
            let got = h.pnl_at(spot);
            assert!((got - want).abs() <= 1e-4, "spot {spot}: {got} vs {want}");
        }
        h.breakevens(&grid())
    });
    let (tree_worst, tree_breakevens) = with_profile(&f4(), LeisenReimer::default(), |p| {
        let h = p.at(front()).unwrap();
        let worst = column("vol_1_00")
            .into_iter()
            .map(|(spot, want)| (h.pnl_at(spot) - want).abs())
            .fold(0.0, f64::max);
        (worst, h.breakevens(&grid()))
    });
    eprintln!("m2_09: the tree is within ${tree_worst:.4} of Black-76 at the table spots");
    assert!(tree_worst <= 0.05, "{tree_worst}");
    assert_close(&tree_breakevens, &black, 0.005, "tree breakevens");
}

// Check 2

#[test]
fn m2_09_f4_breakevens() {
    let found = with_profile(&f4(), BlackScholes, |p| {
        p.at(front()).unwrap().breakevens(&grid())
    });
    let want = anchors().numbers("f4.breakevens.vol_1_00");
    assert_close(&found, &want, 1e-3, "breakevens");
    assert_close(
        &found,
        &[21.3700, 27.7409, 37.7674],
        1e-3,
        "plan breakevens",
    );
}

// Check 3

#[test]
fn m2_09_max_profit_is_unbounded_until_the_calls_net_out() {
    with_profile(&f4(), BlackScholes, |p| {
        let h = p.at(front()).unwrap();
        assert_eq!(h.max_profit(), Extreme::Unbounded);
        assert_eq!(h.max_profit_over(BAND), Extreme::Unbounded);
    });
    let even = Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, -2),
        leg("UVXY", jan_expiry(), "30", Right::Call, 2),
    ])
    .unwrap();
    with_profile(&even, BlackScholes, |p| {
        let h = p.at(front()).unwrap();
        let Extreme::Bounded { amount: best, at } = h.max_profit() else {
            panic!("{:?}", h.max_profit());
        };
        // The peak is near the short strike, and nothing on the grid beats it.
        let curve = h.curve(&grid());
        let top = curve.pnl().iter().copied().fold(f64::MIN, f64::max);
        eprintln!("m2_09: −2 / +2 peaks at {best} with spot {at}");
        assert!(
            amount(best) >= top - 1e-6 && amount(best) <= top + 1.0,
            "{best} vs {top}"
        );
        assert!(matches!(
            h.max_profit_over(BAND),
            Extreme::ModelDependent { .. }
        ));
    });
}

// Check 4

#[test]
fn m2_09_max_loss_is_the_valley_and_a_range_over_the_band() {
    let a = anchors();
    with_profile(&f4(), BlackScholes, |p| {
        let h = p.at(front()).unwrap();
        let Extreme::Bounded { amount: loss, at } = h.max_loss() else {
            panic!("{:?}", h.max_loss());
        };
        let (loss, at) = (amount(loss), f64::try_from(at).unwrap());
        assert!(
            (loss - a.number("f4.max_loss_base")).abs() <= 1e-3,
            "{loss}"
        );
        assert!((loss + 148.2773).abs() <= 1e-3);
        assert!(
            (at - a.number("f4.valley.vol_1_00.spot")).abs() <= 1e-3,
            "{at}"
        );
        assert!((at - 32.4296).abs() <= 1e-3);

        let Extreme::ModelDependent { low, high } = h.max_loss_over(BAND) else {
            panic!("{:?}", h.max_loss_over(BAND));
        };
        let (low, high) = (amount(low), amount(high));
        assert!((low - a.number("f4.max_loss_low")).abs() <= 1e-3, "{low}");
        assert!(
            (high - a.number("f4.max_loss_high")).abs() <= 1e-3,
            "{high}"
        );
        assert!((low + 294.7306).abs() <= 1e-3 && (high + 113.8538).abs() <= 1e-3);

        // At σ = 1.15 the worst is the debit lost as spot → 0, not the valley.
        let (_, rich) = h.band(BAND);
        let Extreme::Bounded { amount, at } = rich.max_loss() else {
            panic!();
        };
        assert_eq!(at, Decimal::ZERO);
        assert!((amount.as_f64() - a.number("f4.pnl_as_spot_goes_to_zero")).abs() <= 1e-3);
    });
}

// Check 5

#[test]
fn m2_09_band_columns_at_every_table_spot() {
    with_profile(&f4(), BlackScholes, |p| {
        let (low, high) = p.at(front()).unwrap().band(BAND);
        assert_eq!((low.shift(), high.shift()), (-BAND, BAND));
        for (edge, vol) in [(low, "vol_0_85"), (high, "vol_1_15")] {
            for (spot, want) in column(vol) {
                let got = edge.pnl_at(spot);
                assert!(
                    (got - want).abs() <= 1e-4,
                    "{vol} spot {spot}: {got} vs {want}"
                );
            }
        }
    });
}

// Check 6

#[test]
fn m2_09_band_breakevens() {
    with_profile(&f4(), BlackScholes, |p| {
        let (low, high) = p.at(front()).unwrap().band(BAND);
        for (edge, vol) in [(low, "vol_0_85"), (high, "vol_1_15")] {
            let want = anchors().numbers(&format!("f4.breakevens.{vol}"));
            assert_close(&edge.breakevens(&grid()), &want, 1e-3, vol);
        }
    });
}

// Check 7

#[test]
fn m2_09_today_curve() {
    with_profile(&f4(), BlackScholes, |p| {
        let now = p.at(today()).unwrap();
        for (spot, want) in [(SPOT, 0.0), (30.0, 37.9578), (40.0, 361.0939)] {
            let got = now.pnl_at(spot);
            assert!((got - want).abs() <= 1e-4, "spot {spot}: {got} vs {want}");
        }
    });
}

// Check 8

#[test]
fn m2_09_a_horizon_after_the_first_expiry_is_refused() {
    with_profile(&f4(), BlackScholes, |p| {
        assert!(p.at(front()).is_ok());
        let after = front() + TimeDelta::days(1);
        assert_eq!(
            p.at(after).err(),
            Some(ProfileError::HorizonPastFirstExpiry)
        );
        let before = today() - TimeDelta::days(1);
        assert_eq!(p.at(before).err(), Some(ProfileError::HorizonBeforeAsOf));
    });
}

// Check 9

#[test]
fn m2_09_roll_forward_settles_the_front_expiry() {
    let price = |s: &str| Price::parse(s).unwrap();
    let calls = leg("UVXY", jan_expiry(), "30", Right::Call, 3);

    let assigned = roll_forward(&f4(), front(), price("27")).unwrap();
    let left = assigned.strategy.unwrap();
    assert_eq!(left.legs().len(), 2);
    assert!(left.legs().contains(&calls));
    let shares = left
        .legs()
        .iter()
        .find(|l| matches!(&l.instrument, Instrument::Shares(s) if s.as_str() == "UVXY"))
        .expect("the assigned calls became shares");
    assert_eq!(shares.quantity, Quantity::new(-200).unwrap());
    assert_eq!(shares.entry, Some(price("25")));
    assert_eq!(assigned.cash, Money::parse("5000").unwrap());

    let expired = roll_forward(&f4(), front(), price("24")).unwrap();
    assert_eq!(expired.strategy.unwrap().legs(), [calls]);
    assert_eq!(expired.cash, Money::parse("0").unwrap());

    // Before the front expiry nothing settles.
    let early = roll_forward(&f4(), today(), price("27")).unwrap();
    assert_eq!(early.strategy.unwrap(), f4());
}
