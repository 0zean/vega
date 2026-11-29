//! Plan unit M2-10: Greeks by expiry. Check numbers refer to docs/PLAN.md;
//! the F4 anchors are in `fixtures/goldens/anchors.json`.
//!
//! F4 today on F3: flat 1.00 vols read sticky strike, r = 0.04, q = 0.

use vega_analytics::dynamics::{StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{GreeksByExpiry, MultiExpiryProfile, SurfaceMarket};
use vega_analytics::pricer::BlackScholes;
use vega_analytics::profile::PositionGreeks;
use vega_domain::{Decimal, Money, NaiveDate, Right, Strategy};
use vega_quant::rates::RateCurve;
use vega_testkit::fixtures::anchors;
use vega_testkit::strategies::{dec_expiry, f4, jan_expiry, leg};

const SPOT: f64 = 23.41;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn with_horizon<R>(
    strategy: &Strategy,
    horizon: NaiveDate,
    body: impl FnOnce(&vega_analytics::multi_expiry::Horizon<'_, BlackScholes>) -> R,
) -> R {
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
    body(&profile.at(horizon).unwrap())
}

fn f4_today() -> GreeksByExpiry {
    with_horizon(&f4(), today(), |h| h.greeks_at(SPOT))
}

fn close(got: f64, want: f64, tolerance: f64, what: &str) {
    assert!((got - want).abs() <= tolerance, "{what}: {got} vs {want}");
}

// Check 1

#[test]
fn m2_10_f4_greeks_today() {
    let a = anchors();
    let g = f4_today();
    let f = |key: &str| a.number(&format!("f4.greeks_today.{key}"));
    close(g.net.delta_shares, f("delta_shares"), 1e-4, "delta");
    close(
        g.net.gamma_shares_per_dollar,
        f("gamma_shares_per_dollar"),
        1e-4,
        "gamma",
    );
    close(
        g.net.theta_per_day,
        f("theta_dollars_per_day"),
        1e-4,
        "theta",
    );
    close(
        g.net.vega_per_point,
        f("vega_dollars_per_point_net"),
        1e-4,
        "net vega",
    );
    close(
        g.tenor_weighted_vega,
        f("tenor_weighted_vega"),
        1e-4,
        "tenor-weighted vega",
    );

    let [dec, jan] = g.by_expiry.as_slice() else {
        panic!("{:?}", g.by_expiry);
    };
    assert_eq!((dec.expiry, dec.days), (dec_expiry(), 21));
    assert_eq!((jan.expiry, jan.days), (jan_expiry(), 49));
    close(
        dec.greeks.vega_per_point,
        f("vega_dollars_per_point_dec"),
        1e-4,
        "Dec vega",
    );
    close(
        jan.greeks.vega_per_point,
        f("vega_dollars_per_point_jan"),
        1e-4,
        "Jan vega",
    );

    // The plan's rounded table.
    close(g.net.delta_shares, 6.2642, 1e-4, "delta");
    close(g.net.gamma_shares_per_dollar, -1.6215, 1e-4, "gamma");
    close(g.net.theta_per_day, 1.2137, 1e-4, "theta");
    close(dec.greeks.vega_per_point, -4.4338, 1e-4, "Dec vega");
    close(jan.greeks.vega_per_point, 9.1525, 1e-4, "Jan vega");
    close(g.net.vega_per_point, 4.7187, 1e-4, "net vega");
    close(g.tenor_weighted_vega, 1.8621, 1e-4, "tenor-weighted vega");
}

// Check 2

fn sum(g: &GreeksByExpiry) -> PositionGreeks {
    g.by_expiry.iter().fold(g.shares, |s, b| PositionGreeks {
        delta_shares: s.delta_shares + b.greeks.delta_shares,
        gamma_shares_per_dollar: s.gamma_shares_per_dollar + b.greeks.gamma_shares_per_dollar,
        vega_per_point: s.vega_per_point + b.greeks.vega_per_point,
        theta_per_day: s.theta_per_day + b.greeks.theta_per_day,
    })
}

fn assert_sums(g: &GreeksByExpiry) {
    let s = sum(g);
    close(s.delta_shares, g.net.delta_shares, 1e-12, "delta");
    close(
        s.gamma_shares_per_dollar,
        g.net.gamma_shares_per_dollar,
        1e-12,
        "gamma",
    );
    close(s.vega_per_point, g.net.vega_per_point, 1e-12, "vega");
    close(s.theta_per_day, g.net.theta_per_day, 1e-12, "theta");
}

#[test]
fn m2_10_buckets_sum_to_the_net() {
    assert_sums(&f4_today());
    // With shares, two legs in one expiry, and at the front expiry, where
    // the Dec calls are intrinsic.
    let mixed = Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, -2),
        leg("UVXY", dec_expiry(), "20", Right::Put, 1),
        leg("UVXY", jan_expiry(), "30", Right::Call, 3),
        vega_domain::Leg::shares(
            vega_testkit::strategies::symbol("UVXY"),
            vega_domain::Quantity::new(-100).unwrap(),
        ),
    ])
    .unwrap();
    for horizon in [today(), dec_expiry().date()] {
        for spot in [15.0, 23.41, 27.0, 40.0] {
            let g = with_horizon(&mixed, horizon, |h| h.greeks_at(spot));
            assert_eq!(g.by_expiry.len(), 2);
            assert_eq!(g.shares.delta_shares, -100.0);
            assert_sums(&g);
        }
    }
    // At the front expiry the Dec bucket is intrinsic: delta only.
    let g = with_horizon(&mixed, dec_expiry().date(), |h| h.greeks_at(27.0));
    let dec = g.by_expiry[0];
    assert_eq!(dec.days, 0);
    assert_eq!(dec.greeks.delta_shares, -200.0);
    assert_eq!(
        (
            dec.greeks.gamma_shares_per_dollar,
            dec.greeks.vega_per_point,
            dec.greeks.theta_per_day
        ),
        (0.0, 0.0, 0.0)
    );
    // Only the live Jan bucket is weighted, at 28 days.
    close(
        g.tenor_weighted_vega,
        g.by_expiry[1].greeks.vega_per_point * (30.0_f64 / 28.0).sqrt(),
        1e-12,
        "tenor-weighted vega at the front expiry",
    );
}

// Check 3

#[test]
fn m2_10_net_delta_is_the_slope_of_the_today_curve() {
    with_horizon(&f4(), today(), |h| {
        for spot in [18.0, SPOT, 30.0] {
            let step = 1e-3;
            let slope = (h.pnl_at(spot + step) - h.pnl_at(spot - step)) / (2.0 * step);
            let delta = h.greeks_at(spot).net.delta_shares;
            close(delta, slope, 1e-4, &format!("delta at {spot}"));
        }
    });
}
