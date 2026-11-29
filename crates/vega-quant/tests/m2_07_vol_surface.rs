//! Plan unit M2-07: the vol surface and its quality gate. Check numbers
//! refer to docs/PLAN.md.

use vega_domain::Right::{Call, Put};
use vega_domain::{Expiry, QuoteQuality, TimeDelta};
use vega_quant::black::{Market, black76};
use vega_quant::essvi::{Essvi, SliceQuotes, VolQuote};
use vega_quant::implied_vol::implied_vol;
use vega_quant::surface::{ExpiryQuotes, SliceQuality, SurfaceError, VolSurface};
use vega_testkit::fixtures::{anchors, uvxy_chain};
use vega_testkit::strategies::{dec_expiry, jan_expiry};

const DEC_YEARS: f64 = 21.0 / 365.0;
const JAN_YEARS: f64 = 49.0 / 365.0;

fn feb_expiry() -> Expiry {
    Expiry::from_ymd(2027, 2, 19).unwrap()
}

/// Quotes with no spread at the vols `params` gives, k from −0.6 to 0.6.
fn exact(expiry: Expiry, params: Essvi, years: f64) -> ExpiryQuotes {
    ExpiryQuotes {
        expiry,
        quotes: SliceQuotes {
            years,
            quotes: (-12..=12)
                .map(|i| {
                    let k = 0.05 * f64::from(i);
                    let vol = params.vol(k, years);
                    VolQuote {
                        log_moneyness: k,
                        bid: vol,
                        ask: vol,
                        mid: vol,
                    }
                })
                .collect(),
        },
    }
}

/// A flat smile at `vol`.
fn flat(vol: f64, years: f64) -> Essvi {
    Essvi {
        theta: vol * vol * years,
        rho: 0.0,
        psi: 0.0,
    }
}

// Check 1

#[test]
fn m2_07_at_calibrated_nodes_the_surface_is_the_slice_formula() {
    let short = Essvi {
        theta: 0.04,
        rho: -0.4,
        psi: 0.15,
    };
    let long = Essvi {
        theta: 0.10,
        rho: -0.35,
        psi: 0.24,
    };
    let surface = VolSurface::build(&[
        exact(dec_expiry(), short, 0.1),
        exact(jan_expiry(), long, 0.3),
    ])
    .unwrap();
    for (expiry, years) in [(dec_expiry(), 0.1), (jan_expiry(), 0.3)] {
        let fit = surface.fit(expiry).unwrap();
        assert_eq!(surface.quality(expiry), Some(SliceQuality::Fitted));
        for step in -100..=100 {
            let k = 0.01 * f64::from(step);
            let point = surface.at(k, years);
            let w = fit.params.total_variance(k);
            assert!((point.total_variance - w).abs() <= 1e-12, "k = {k}");
            assert!((point.vol - fit.params.vol(k, years)).abs() <= 1e-12);
        }
    }
}

// Check 2

#[test]
fn m2_07_between_expiries_total_variance_is_linear_in_time() {
    let surface = VolSurface::build(&[
        exact(dec_expiry(), flat(1.00, DEC_YEARS), DEC_YEARS),
        exact(jan_expiry(), flat(0.80, JAN_YEARS), JAN_YEARS),
    ])
    .unwrap();
    let thirty = surface.at(0.0, 30.0 / 365.0).vol;
    let expected = anchors().number("m1_09.cm30_dec_1_00_jan_0_80");
    assert!((thirty - expected).abs() <= 1e-6, "{thirty} vs {expected}");
    assert!((thirty - 0.900555).abs() <= 1e-6);

    // Off the money too, on a skewed pair: w(k, t) is the straight line
    // between the two smiles' total variances at k.
    let short = Essvi {
        theta: 0.04,
        rho: -0.4,
        psi: 0.15,
    };
    let long = Essvi {
        theta: 0.10,
        rho: -0.35,
        psi: 0.24,
    };
    let surface = VolSurface::build(&[
        exact(dec_expiry(), short, 0.1),
        exact(jan_expiry(), long, 0.3),
    ])
    .unwrap();
    let (near, far) = (
        surface.fit(dec_expiry()).unwrap().params,
        surface.fit(jan_expiry()).unwrap().params,
    );
    for k in [-0.5, -0.2, 0.0, 0.3, 0.6] {
        for t in [0.12, 0.2, 0.25] {
            let weight = (t - 0.1) / 0.2;
            let want =
                near.total_variance(k) + weight * (far.total_variance(k) - near.total_variance(k));
            let got = surface.at(k, t).total_variance;
            assert!((got - want).abs() <= 1e-12, "k {k} t {t}: {got} vs {want}");
        }
    }
}

// Check 3

/// The smile of an even mixture of two lognormals, forwards 15% either
/// side of 100, each at 15% vol: a W, which no eSSVI slice can follow.
/// Bands are half a vol point either side.
fn w_shaped(expiry: Expiry, years: f64) -> ExpiryQuotes {
    let forward = 100.0;
    ExpiryQuotes {
        expiry,
        quotes: SliceQuotes {
            years,
            quotes: (-8..=8)
                .map(|i| {
                    let k = 0.05 * f64::from(i);
                    let strike = forward * f64::exp(k);
                    let right = if k >= 0.0 { Call } else { Put };
                    let price = 0.5 * black76(right, 85.0, strike, 0.15, years, 1.0)
                        + 0.5 * black76(right, 115.0, strike, 0.15, years, 1.0);
                    let vol = implied_vol(right, price, forward, strike, years, 1.0).unwrap();
                    VolQuote {
                        log_moneyness: k,
                        bid: vol - 0.005,
                        ask: vol + 0.005,
                        mid: vol,
                    }
                })
                .collect(),
        },
    }
}

#[test]
fn m2_07_a_rejected_slice_falls_back_to_its_quotes() {
    let event = w_shaped(jan_expiry(), JAN_YEARS);
    let surface = VolSurface::build(&[
        exact(dec_expiry(), flat(0.20, DEC_YEARS), DEC_YEARS),
        event.clone(),
        exact(feb_expiry(), flat(0.30, 84.0 / 365.0), 84.0 / 365.0),
    ])
    .unwrap();
    assert_eq!(surface.quality(dec_expiry()), Some(SliceQuality::Fitted));
    assert_eq!(surface.quality(jan_expiry()), Some(SliceQuality::Fallback));
    assert_eq!(surface.quality(feb_expiry()), Some(SliceQuality::Fitted));
    assert!(!surface.fit(jan_expiry()).unwrap().quality.is_accepted());

    let quotes = &event.quotes.quotes;
    for q in quotes {
        let point = surface.at(q.log_moneyness, JAN_YEARS);
        assert!(
            (point.vol - q.mid).abs() <= 1e-12,
            "{} vs {}",
            point.vol,
            q.mid
        );
    }
    // Between quotes, total variance is the straight line in k.
    for pair in quotes.windows(2) {
        let k = 0.5 * (pair[0].log_moneyness + pair[1].log_moneyness);
        let want = 0.5 * (pair[0].mid.powi(2) + pair[1].mid.powi(2)) * JAN_YEARS;
        let got = surface.at(k, JAN_YEARS).total_variance;
        assert!((got - want).abs() <= 1e-12, "k {k}: {got} vs {want}");
    }
    // Beyond them, the end quote's vol.
    let last = quotes[quotes.len() - 1];
    assert!((surface.at(1.0, JAN_YEARS).vol - last.mid).abs() <= 1e-12);
    // And the fallback slice joins its neighbours in time.
    let t = 35.0 / 365.0;
    let w_dec = 0.20 * 0.20 * DEC_YEARS;
    let w_jan = quotes[8].mid.powi(2) * JAN_YEARS;
    let want = w_dec + (t - DEC_YEARS) / (JAN_YEARS - DEC_YEARS) * (w_jan - w_dec);
    assert!((surface.at(0.0, t).total_variance - want).abs() <= 1e-12);
}

// Check 4

#[test]
fn m2_07_outside_the_quoted_strikes_the_surface_says_it_extrapolates() {
    // Quotes span k in [−0.6, 0.6] at both expiries.
    let surface = VolSurface::build(&[
        exact(dec_expiry(), flat(1.00, DEC_YEARS), DEC_YEARS),
        exact(jan_expiry(), flat(0.80, JAN_YEARS), JAN_YEARS),
    ])
    .unwrap();
    for t in [10.0 / 365.0, DEC_YEARS, 30.0 / 365.0, JAN_YEARS] {
        for k in [-0.6, -0.3, 0.0, 0.45, 0.6] {
            assert!(!surface.at(k, t).extrapolated, "k {k} t {t}");
        }
        for k in [-0.61, -1.5, 0.61, 2.0] {
            assert!(surface.at(k, t).extrapolated, "k {k} t {t}");
        }
    }
    // Past the last expiry everything is extrapolated, at the last vol.
    let beyond = surface.at(0.0, 100.0 / 365.0);
    assert!(beyond.extrapolated);
    assert!((beyond.vol - 0.80).abs() <= 1e-12);

    // A narrower expiry narrows the range between it and its neighbour.
    let mut narrow = exact(jan_expiry(), flat(0.80, JAN_YEARS), JAN_YEARS);
    narrow
        .quotes
        .quotes
        .retain(|q| q.log_moneyness.abs() <= 0.3 + 1e-9);
    let surface = VolSurface::build(&[
        exact(dec_expiry(), flat(1.00, DEC_YEARS), DEC_YEARS),
        narrow,
    ])
    .unwrap();
    assert!(!surface.at(0.5, DEC_YEARS).extrapolated);
    assert!(surface.at(0.5, 30.0 / 365.0).extrapolated);
    assert!(surface.at(0.5, JAN_YEARS).extrapolated);
}

#[test]
fn m2_07_a_surface_needs_an_expiry() {
    assert_eq!(VolSurface::build(&[]), Err(SurfaceError::NoExpiries));
}

// Check 5

/// F3's two-sided quotes as European implied vols on the model forward:
/// calls at and above it, puts below.
fn f3() -> Vec<ExpiryQuotes> {
    let chain = uvxy_chain();
    let snapshot = &chain.snapshot;
    let as_of = snapshot.as_of();
    let market = Market {
        spot: snapshot.spot().as_f64(),
        rate: chain.model.rate,
        carry_yield: chain.model.carry_yield,
    };
    snapshot
        .slices()
        .iter()
        .map(|slice| {
            let years = slice.expiry().year_fraction(as_of.date_naive());
            let (forward, discount) = (market.forward(years), market.discount(years));
            let quotes = slice
                .calls()
                .rows()
                .filter_map(|call| {
                    let strike = call.contract.strike;
                    let k = strike.as_f64();
                    let (right, row) = if k >= forward {
                        (Call, call)
                    } else {
                        (Put, slice.puts().get(strike)?)
                    };
                    let q = row.quote;
                    if q.quality(as_of, TimeDelta::seconds(30)) != QuoteQuality::TwoSided {
                        return None;
                    }
                    let iv =
                        |price: f64| implied_vol(right, price, forward, k, years, discount).ok();
                    Some(VolQuote {
                        log_moneyness: (k / forward).ln(),
                        bid: iv(q.bid().as_f64())?,
                        ask: iv(q.ask().as_f64())?,
                        mid: iv(q.mid().as_f64())?,
                    })
                })
                .collect();
            ExpiryQuotes {
                expiry: slice.expiry(),
                quotes: SliceQuotes { years, quotes },
            }
        })
        .collect()
}

#[test]
fn m2_07_f3_is_one_hundred_percent_everywhere() {
    let slices = f3();
    let surface = VolSurface::build(&slices).unwrap();
    let (dec, jan) = (slices[0].quotes.years, slices[1].quotes.years);
    let mut worst: f64 = 0.0;
    for s in &slices {
        assert_eq!(surface.quality(s.expiry), Some(SliceQuality::Fitted));
    }
    for t in [0.5 * dec, dec, 0.5 * (dec + jan), jan, 1.5 * jan] {
        for step in -150..=150 {
            let k = 0.01 * f64::from(step);
            let vol = surface.at(k, t).vol;
            worst = worst.max((vol - 1.0).abs());
            assert!((vol - 1.0).abs() <= 1e-4, "k {k} t {t}: {vol}");
        }
    }
    eprintln!("m2_07: F3's surface is within {worst:.2e} of 100% for k in [−1.5, 1.5]");
}
