//! Plan unit M5-03: the no-trade band and its trigger prices. Check
//! numbers refer to docs/PLAN.md; F4's gamma is in
//! `fixtures/goldens/anchors.json`.

use vega_analytics::adjusted_delta::{Scaling, SpotVol, adjusted_delta};
use vega_analytics::band::{BandInputs, TriggerGrid, half_width, triggers};
use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{Horizon, MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_domain::{Money, NaiveDate, Right, Strategy};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{dec_expiry, f4, leg};

const SPOT: f64 = 23.41;
const RATE: f64 = 0.04;
const DAYS_TO_DEC: f64 = 21.0;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

/// `body` on `strategy` today on F3's market: flat 1.00 vols, r = 0.04.
fn with_today<R>(strategy: &Strategy, body: impl FnOnce(&Horizon<'_, BlackScholes>) -> R) -> R {
    let rates = RateCurve::flat(RATE).unwrap();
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
    let profile = MultiExpiryProfile::new(strategy, Money::ZERO, market, BlackScholes).unwrap();
    body(&profile.at(today()).unwrap())
}

fn f4_gamma() -> f64 {
    anchors().number("f4.greeks_today.gamma_shares_per_dollar")
}

fn f4_band() -> BandInputs {
    BandInputs {
        cost: 0.002,
        risk_aversion: 0.001,
        spot: SPOT,
        gamma: f4_gamma(),
        rate: RATE,
        years: DAYS_TO_DEC / 365.0,
    }
}

const TENOR_SCALED: SpotVol = SpotVol {
    per_dollar: 0.02,
    scaling: Scaling::TenorScaled,
};

// Check 1

#[test]
fn m5_03_f4_half_width() {
    let h = half_width(&f4_band());
    assert!((h - 5.6902).abs() <= 1e-4, "{h}");
    // The same from the profile's own gamma at spot.
    let gamma = with_today(&f4(), |h| h.greeks_at(SPOT).net.gamma_shares_per_dollar);
    assert!((gamma - f4_gamma()).abs() <= 1e-6, "{gamma}");
}

// Check 2

#[test]
fn m5_03_the_band_widens_with_cost_and_narrows_with_risk_aversion() {
    let base = f4_band();
    let h = half_width(&base);
    let with = |change: fn(&mut BandInputs)| {
        let mut inputs = base;
        change(&mut inputs);
        half_width(&inputs)
    };
    assert!(with(|b| b.cost *= 2.0) > h);
    assert!(with(|b| b.cost /= 2.0) < h);
    assert!(with(|b| b.risk_aversion *= 2.0) < h);
    assert!(with(|b| b.risk_aversion /= 2.0) > h);
    let doubled = with(|b| b.gamma *= 2.0);
    assert!((doubled / h - 1.587401).abs() <= 1e-6, "{}", doubled / h);
}

// Check 3

#[test]
fn m5_03_no_gamma_no_band() {
    let flat = BandInputs {
        gamma: 0.0,
        ..f4_band()
    };
    assert_eq!(half_width(&flat), 0.0);
}

// Check 4

/// F4's triggers for a band from `inputs`, each checked to sit on an edge.
fn f4_triggers(inputs: &BandInputs) -> (f64, vega_analytics::band::Triggers) {
    let h = half_width(inputs);
    let found = with_today(&f4(), |horizon| {
        let delta = |s: f64| adjusted_delta(&horizon.greeks_at(s), &TENOR_SCALED).adjusted;
        let found = triggers(delta, SPOT, h, &TriggerGrid::around(SPOT));
        for trigger in [found.below, found.above].into_iter().flatten() {
            let d = delta(trigger);
            assert!(
                (d.abs() - h).abs() <= 1e-6,
                "at {trigger}: adjusted delta {d}, band ±{h}"
            );
        }
        found
    });
    (h, found)
}

#[test]
fn m5_03_adjusted_delta_is_at_the_band_edge_at_each_trigger() {
    // At 20 basis points F4's adjusted delta today, 9.99 shares, is already
    // above the 5.69-share band. Falling spot brings it back to +H; above
    // spot it stays outside across the grid, so there is no trigger there.
    let (_, found) = f4_triggers(&f4_band());
    let below = found.below.expect("delta falls to the band below spot");
    assert!(below < SPOT, "{below}");
    assert_eq!(found.above, None);

    // At 2% the band is ±12.26 shares and F4 starts inside it: it leaves
    // through +H on both sides, as delta peaks near 17 to 20 and climbs
    // again past 26.
    let wide = BandInputs {
        cost: 0.02,
        ..f4_band()
    };
    let (h, found) = f4_triggers(&wide);
    assert!(h > 9.99, "{h}");
    let (below, above) = (found.below.unwrap(), found.above.unwrap());
    assert!(below < SPOT && SPOT < above, "{below} {above}");
}

// Check 5

#[test]
fn m5_03_no_trigger_where_delta_stays_inside_the_band() {
    // A far out-of-the-money call: delta runs from 0 up to 100 shares and
    // never below zero, so with a 10-share band it leaves only upward
    // (0.47 shares today, 18.2 at 1.5× spot).
    let call = Strategy::new([leg("UVXY", dec_expiry(), "45", Right::Call, 1)]).unwrap();
    let none = SpotVol {
        per_dollar: 0.0,
        scaling: Scaling::Uniform,
    };
    with_today(&call, |horizon| {
        let delta = |s: f64| adjusted_delta(&horizon.greeks_at(s), &none).adjusted;
        assert!(delta(SPOT).abs() < 10.0);
        let found = triggers(delta, SPOT, 10.0, &TriggerGrid::around(SPOT));
        assert_eq!(found.below, None);
        let above = found
            .above
            .expect("delta reaches 10 shares before 1.5× spot");
        assert!((delta(above) - 10.0).abs() <= 1e-6);

        // A band it never reaches inside the grid: no trigger either side.
        let found = triggers(delta, SPOT, 20.0, &TriggerGrid::around(SPOT));
        assert_eq!((found.below, found.above), (None, None));
    });
}
