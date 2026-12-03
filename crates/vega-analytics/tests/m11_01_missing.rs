//! Plan unit M11-01, check 4, as the market model reports it: an expiry
//! whose smile cannot lie above its neighbour's is left off the surface and
//! is `Missing`. The fit's own checks are
//! `crates/vega-quant/tests/m11_01_calendar.rs`.

use std::str::FromStr;

use vega_analytics::dynamics::ImpliedVols;
use vega_analytics::forward::ExpiryForward;
use vega_analytics::market::{ExpiryQuotes, MarketModel, SliceQuotes, SurfaceQuality, VolQuote};
use vega_analytics::multi_expiry::RateCurve;
use vega_domain::{Expiry, NaiveDate, Stat};
use vega_quant::essvi::Essvi;
use vega_testkit::strategies::{dec_expiry, jan_expiry};

const SPOT: f64 = 23.41;
const RATE: f64 = 0.04;

fn today() -> NaiveDate {
    NaiveDate::from_str("2026-11-20").unwrap()
}

fn forward(expiry: Expiry) -> ExpiryForward {
    let days = expiry.days_from(today());
    ExpiryForward {
        expiry,
        days,
        rate: RATE,
        carry_yield: Stat::unavailable("too_few_pairs"),
        forward: SPOT * (RATE * days as f64 / Expiry::DAYS_PER_YEAR).exp(),
        assumed: true,
        pairs: 0,
    }
}

/// `expiry`'s quotes at the vols `params` gives, a fifth of a vol point
/// either side.
fn quoted(expiry: Expiry, params: Essvi) -> Option<ExpiryQuotes> {
    let years = expiry.days_from(today()) as f64 / Expiry::DAYS_PER_YEAR;
    Some(ExpiryQuotes {
        expiry,
        quotes: SliceQuotes {
            years,
            quotes: (-12..=12)
                .map(|i| {
                    let k = 0.05 * f64::from(i);
                    let vol = params.vol(k, years);
                    VolQuote {
                        log_moneyness: k,
                        bid: vol - 0.002,
                        ask: vol + 0.002,
                        mid: vol,
                    }
                })
                .collect(),
        },
    })
}

fn model(january: Essvi) -> MarketModel {
    let december = Essvi {
        theta: 0.040,
        rho: 0.0,
        psi: 0.15,
    };
    MarketModel::from_parts(
        today(),
        SPOT,
        RateCurve::flat(RATE).unwrap(),
        vec![forward(dec_expiry()), forward(jan_expiry())],
        vec![
            quoted(dec_expiry(), december),
            quoted(jan_expiry(), january),
        ],
    )
    .unwrap()
}

#[test]
fn m11_01_an_expiry_with_no_feasible_smile_is_missing_from_the_surface() {
    // January's total variance at the money is under December's: no smile
    // through its quotes lies above December's.
    let model_ = model(Essvi {
        theta: 0.035,
        rho: 0.5,
        psi: 0.32,
    });
    let qualities: Vec<SurfaceQuality> = model_.expiries().iter().map(|e| e.quality).collect();
    assert_eq!(qualities, [SurfaceQuality::Fitted, SurfaceQuality::Missing]);
    assert_eq!(model_.expiries()[1].quotes, 0);
    // The surface still answers at January's tenor, from December's smile.
    let days = jan_expiry().days_from(today()) as f64;
    let vol = model_.vol(SPOT, days);
    assert!(vol.is_finite() && vol > 0.0, "{vol}");
}

#[test]
fn m11_01_an_expiry_above_its_neighbour_is_on_the_surface() {
    let model = model(Essvi {
        theta: 0.085,
        rho: -0.1,
        psi: 0.22,
    });
    let qualities: Vec<SurfaceQuality> = model.expiries().iter().map(|e| e.quality).collect();
    assert_eq!(qualities, [SurfaceQuality::Fitted, SurfaceQuality::Fitted]);
}
