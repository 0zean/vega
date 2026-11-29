//! Plan unit M2-08: vol dynamics. Check numbers refer to docs/PLAN.md.
//!
//! Surface A is a closure: ATM 1.00 at spot 23.41 for every tenor, skew
//! σ(K) = 1.00 + 0.20·ln(K / spot). Surface B is an M2-07 surface of flat
//! smiles, 1.10 at 21 days and 0.95 at 49, read through `SurfaceVols`.
//! Today is F3's date, 2026-11-27: Dec 18 is 21 days out, Jan 15 is 49.

use std::collections::BTreeMap;

use vega_analytics::dynamics::{
    ImpliedVols, LegVol, MIN_VOL, Manual, SpotVolBeta, StickyMoneyness, StickyStrike, SurfaceVols,
    TermRoll, VolDynamics, VolFn, VolQuery,
};
use vega_domain::{Expiry, NaiveDate, TimeDelta};
use vega_quant::essvi::{Essvi, SliceQuotes, VolQuote};
use vega_quant::rates::RateCurve;
use vega_quant::surface::{ExpiryQuotes, VolSurface};
use vega_testkit::strategies::{dec_expiry, jan_expiry};

const SPOT: f64 = 23.41;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn days_later(days: i64) -> NaiveDate {
    today() + TimeDelta::days(days)
}

fn surface_a() -> VolFn<impl Fn(f64, f64) -> f64 + Copy> {
    VolFn {
        today: today(),
        spot: SPOT,
        vol: |strike: f64, _days: f64| 1.00 + 0.20 * (strike / SPOT).ln(),
    }
}

fn flat_slice(expiry: Expiry, vol: f64) -> ExpiryQuotes {
    let years = expiry.year_fraction(today());
    let params = Essvi {
        theta: vol * vol * years,
        rho: 0.0,
        psi: 0.0,
    };
    ExpiryQuotes {
        expiry,
        quotes: SliceQuotes {
            years,
            quotes: (-12..=12)
                .map(|i| {
                    let k = 0.05 * f64::from(i);
                    let v = params.vol(k, years);
                    VolQuote {
                        log_moneyness: k,
                        bid: v,
                        ask: v,
                        mid: v,
                    }
                })
                .collect(),
        },
    }
}

fn surface_b() -> VolSurface {
    VolSurface::build(&[
        flat_slice(dec_expiry(), 1.10),
        flat_slice(jan_expiry(), 0.95),
    ])
    .unwrap()
}

fn rates() -> RateCurve {
    RateCurve::flat(0.04).unwrap()
}

fn query(strike: f64, expiry: Expiry, spot: f64, at: NaiveDate) -> VolQuery {
    VolQuery {
        strike,
        expiry,
        spot,
        at,
    }
}

fn vol(model: &dyn VolDynamics, q: VolQuery, vols: &dyn ImpliedVols) -> f64 {
    let leg = model.vol(&q, vols);
    assert!(!leg.floored, "{q:?}");
    leg.vol
}

// Check 1

#[test]
fn m2_08_sticky_strike_keeps_todays_vol_at_any_spot_and_date() {
    let a = surface_a();
    for spot in [10.0, 23.41, 26.0, 60.0] {
        for at in [today(), days_later(10), days_later(21)] {
            for expiry in [dec_expiry(), jan_expiry()] {
                let v = vol(&StickyStrike, query(30.0, expiry, spot, at), &a);
                assert!((v - 1.049607).abs() <= 1e-6, "spot {spot} {at}: {v}");
            }
        }
    }
}

// Check 2

#[test]
fn m2_08_sticky_moneyness_moves_the_smile_with_spot() {
    let a = surface_a();
    for at in [today(), days_later(21)] {
        let v = vol(&StickyMoneyness, query(30.0, jan_expiry(), 26.0, at), &a);
        assert!((v - 1.028620).abs() <= 1e-6, "{v}");
    }
    // At today's spot it is sticky strike.
    let v = vol(
        &StickyMoneyness,
        query(30.0, jan_expiry(), SPOT, today()),
        &a,
    );
    assert!((v - 1.049607).abs() <= 1e-6);
}

// Check 3

#[test]
fn m2_08_spot_vol_beta_shifts_atm_more_at_short_tenors() {
    let a = surface_a();
    let model = SpotVolBeta { beta_30_days: 0.9 };
    // The Jan leg with 28 days left, at the Dec expiry; and today, 49 days.
    for (at, want) in [(days_later(21), 0.097755), (today(), 0.073896)] {
        let atm = vol(&model, query(26.0, jan_expiry(), 26.0, at), &a);
        let shift = atm - 1.00;
        assert!((shift - want).abs() <= 1e-6, "{at}: shift {shift}");
    }
    // At today's spot there is no shift.
    let v = vol(&model, query(SPOT, jan_expiry(), SPOT, today()), &a);
    assert!((v - 1.00).abs() <= 1e-12);
}

// Check 4

#[test]
fn m2_08_term_roll_reads_the_shorter_tenor_off_todays_term_structure() {
    let (surface, rates) = (surface_b(), rates());
    let b = SurfaceVols {
        surface: &surface,
        rates: &rates,
        carry_yield: 0.0,
        today: today(),
        spot: SPOT,
    };
    for strike in [18.0, 23.41, 30.0] {
        let jan = vol(
            &TermRoll,
            query(strike, jan_expiry(), SPOT, days_later(21)),
            &b,
        );
        assert!((jan - 1.037048).abs() <= 1e-6, "K {strike}: {jan}");
        // Today, the Jan leg is at its own tenor.
        let now = vol(&TermRoll, query(strike, jan_expiry(), SPOT, today()), &b);
        assert!((now - 0.95).abs() <= 1e-9, "{now}");
        // Sticky strike does not roll.
        let fixed = vol(
            &StickyStrike,
            query(strike, jan_expiry(), SPOT, days_later(21)),
            &b,
        );
        assert!((fixed - 0.95).abs() <= 1e-9, "{fixed}");
    }
}

// Check 5

#[test]
fn m2_08_manual_offsets_move_only_their_expiry() {
    let (surface, rates) = (surface_b(), rates());
    let b = SurfaceVols {
        surface: &surface,
        rates: &rates,
        carry_yield: 0.0,
        today: today(),
        spot: SPOT,
    };
    let a = surface_a();
    let model = Manual {
        offsets: BTreeMap::from([(jan_expiry(), 0.05)]),
    };
    for vols in [&a as &dyn ImpliedVols, &b] {
        for strike in [18.0, 23.41, 30.0] {
            for spot in [20.0, 26.0] {
                let at = days_later(7);
                let base = |expiry| vol(&StickyStrike, query(strike, expiry, spot, at), vols);
                let manual = |expiry| vol(&model, query(strike, expiry, spot, at), vols);
                let jan = manual(jan_expiry()) - base(jan_expiry());
                assert!((jan - 0.05).abs() <= 1e-12, "{jan}");
                assert_eq!(manual(dec_expiry()), base(dec_expiry()));
            }
        }
    }
}

// Check 6

#[test]
fn m2_08_every_model_gives_a_finite_vol_of_at_least_one_point() {
    let (surface, rates) = (surface_b(), rates());
    let b = SurfaceVols {
        surface: &surface,
        rates: &rates,
        carry_yield: 0.0,
        today: today(),
        spot: SPOT,
    };
    let a = surface_a();
    let models: [&dyn VolDynamics; 6] = [
        &StickyStrike,
        &StickyMoneyness,
        &SpotVolBeta { beta_30_days: 0.9 },
        &SpotVolBeta { beta_30_days: -0.5 },
        &TermRoll,
        &Manual {
            offsets: BTreeMap::from([(dec_expiry(), -2.0), (jan_expiry(), 0.05)]),
        },
    ];
    let mut floored = 0;
    let mut checked = 0;
    for vols in [&a as &dyn ImpliedVols, &b] {
        for model in models {
            for step in 2..=400 {
                let spot = 0.5 * f64::from(step);
                for strike in [5.0, 15.0, 23.0, 30.0, 45.0] {
                    for expiry in [dec_expiry(), jan_expiry()] {
                        for at in [today(), days_later(14), days_later(21)] {
                            let LegVol { vol, floored: flag } =
                                model.vol(&query(strike, expiry, spot, at), vols);
                            assert!(vol.is_finite() && vol >= MIN_VOL, "{vol}");
                            if flag {
                                assert_eq!(vol, MIN_VOL);
                                floored += 1;
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    eprintln!("m2_08: {checked} vols, {floored} floored at {MIN_VOL}");
    // A rising spot-vol beta at spot 1 and the −2.00 Dec offset both floor.
    assert!(floored > 0);

    // A source with no number is floored and flagged, not passed on.
    let broken = VolFn {
        today: today(),
        spot: SPOT,
        vol: |_: f64, _: f64| f64::NAN,
    };
    let leg = StickyStrike.vol(&query(30.0, dec_expiry(), SPOT, today()), &broken);
    assert_eq!(
        leg,
        LegVol {
            vol: MIN_VOL,
            floored: true
        }
    );
    // Spot-vol beta at spot 1 is one of the floored cases.
    let low = SpotVolBeta { beta_30_days: 0.9 }.vol(&query(1.0, dec_expiry(), 1.0, today()), &a);
    assert!(low.floored);
}
