//! Plan unit M2-06: eSSVI slice calibration. Check numbers refer to
//! docs/PLAN.md. Check 3's noisy quotes and its RMSE threshold come from
//! `tools/goldens/generate.py` (`fixtures/goldens/essvi_noisy.json`).

use serde_json::Value;
use vega_domain::Right::{Call, Put};
use vega_domain::{QuoteQuality, TimeDelta};
use vega_quant::black::{self, Market, black76};
use vega_quant::essvi::{
    self, Essvi, FitQuality, MAX_EVALUATIONS, SliceFit, SliceQuotes, VolQuote,
};
use vega_quant::implied_vol::implied_vol;
use vega_testkit::fixtures::{fixtures_dir, uvxy_chain};

const SHORT: Essvi = Essvi {
    theta: 0.04,
    rho: -0.4,
    psi: 0.15,
};
const LONG: Essvi = Essvi {
    theta: 0.10,
    rho: -0.35,
    psi: 0.24,
};

/// Quotes with no spread at the vols `params` gives, k from −0.6 to 0.6.
fn exact(params: Essvi, years: f64) -> SliceQuotes {
    SliceQuotes {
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
    }
}

fn noisy_document() -> Value {
    let text = std::fs::read_to_string(fixtures_dir().join("goldens/essvi_noisy.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn noisy() -> Vec<(SliceQuotes, Essvi, f64)> {
    let document = noisy_document();
    document["slices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let f = |v: &Value, key: &str| v[key].as_f64().unwrap();
            let quotes = s["quotes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|q| VolQuote {
                    log_moneyness: f(q, "k"),
                    bid: f(q, "bid"),
                    ask: f(q, "ask"),
                    mid: f(q, "mid"),
                })
                .collect();
            let truth = Essvi {
                theta: f(&s["true"], "theta"),
                rho: f(&s["true"], "rho"),
                psi: f(&s["true"], "psi"),
            };
            (
                SliceQuotes {
                    years: f(s, "years"),
                    quotes,
                },
                truth,
                f(s, "rmse_true"),
            )
        })
        .collect()
}

fn assert_arbitrage_free(fits: &[SliceFit]) {
    for (i, fit) in fits.iter().enumerate() {
        for step in -150..=150 {
            let k = 0.01 * f64::from(step);
            let g = fit.params.density_factor(k);
            assert!(
                g >= 0.0,
                "slice {i}: butterfly arbitrage at k = {k}: g = {g}"
            );
            if i > 0 {
                let (near, far) = (fits[i - 1].params, fit.params);
                assert!(
                    far.total_variance(k) >= near.total_variance(k),
                    "slices {} and {i} cross at k = {k}",
                    i - 1
                );
            }
        }
    }
}

// Check 1

#[test]
fn m2_06_noise_free_quotes_give_back_their_parameters() {
    let fits = essvi::calibrate(&[exact(SHORT, 0.1), exact(LONG, 0.3)]).unwrap();
    for (fit, truth) in fits.iter().zip([SHORT, LONG]) {
        let p = fit.params;
        eprintln!("m2_06: recovered {p:?} in {} evaluations", fit.evaluations);
        assert!((p.theta - truth.theta).abs() <= 1e-6, "{p:?} vs {truth:?}");
        assert!((p.rho - truth.rho).abs() <= 1e-6, "{p:?} vs {truth:?}");
        assert!((p.psi - truth.psi).abs() <= 1e-6, "{p:?} vs {truth:?}");
        assert!(fit.quality.is_accepted());
    }
}

// Check 2

#[test]
fn m2_06_fitted_slices_are_butterfly_free_and_do_not_cross() {
    assert_arbitrage_free(&essvi::calibrate(&[exact(SHORT, 0.1), exact(LONG, 0.3)]).unwrap());
    let slices: Vec<SliceQuotes> = noisy().into_iter().map(|(s, _, _)| s).collect();
    assert_arbitrage_free(&essvi::calibrate(&slices).unwrap());
    assert_arbitrage_free(&essvi::calibrate(&f3()).unwrap());
}

// Check 3

#[test]
fn m2_06_noisy_quotes_fit_inside_their_bands_better_than_the_truth() {
    let threshold = noisy_document()["rmse_threshold"].as_f64().unwrap();
    let cases = noisy();
    let slices: Vec<SliceQuotes> = cases.iter().map(|(s, _, _)| s.clone()).collect();
    let fits = essvi::calibrate(&slices).unwrap();
    for ((slice, _, rmse_true), fit) in cases.iter().zip(&fits) {
        let inside = slice
            .quotes
            .iter()
            .filter(|q| {
                let vol = fit.params.vol(q.log_moneyness, slice.years);
                q.bid <= vol && vol <= q.ask
            })
            .count();
        let share = inside as f64 / slice.quotes.len() as f64;
        let rmse = fit.quality.rmse();
        eprintln!(
            "m2_06: noisy slice {}y: {:.0}% inside, rmse {rmse:.6} under {threshold:.6} (the truth's is {rmse_true:.6})",
            slice.years,
            100.0 * share
        );
        assert!(share >= 0.95, "{share}");
        assert!(rmse <= threshold, "{rmse} vs {threshold}");
        assert!(fit.quality.is_accepted());
    }
}

// Check 4

/// F3's two-sided quotes as European implied vols on the model forward:
/// calls at and above it, puts below.
fn f3() -> Vec<SliceQuotes> {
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
            SliceQuotes { years, quotes }
        })
        .collect()
}

#[test]
fn m2_06_f3_fits_its_flat_vol() {
    let chain = uvxy_chain();
    let spot = chain.snapshot.spot().as_f64();
    let market = Market {
        spot,
        rate: chain.model.rate,
        carry_yield: 0.0,
    };
    let slices = f3();
    let fits = essvi::calibrate(&slices).unwrap();
    let mut checked = 0;
    for (slice, fit) in slices.iter().zip(&fits) {
        let forward = market.forward(slice.years);
        for q in &slice.quotes {
            let strike = forward * q.log_moneyness.exp();
            let right = if strike >= forward { Call } else { Put };
            if black::greeks(right, &market, strike, 1.0, slice.years).vega < 0.5 {
                continue;
            }
            let vol = fit.params.vol(q.log_moneyness, slice.years);
            assert!(
                (vol - 1.0).abs() <= 1e-4,
                "{}y K={strike:.2}: {vol}",
                slice.years
            );
            checked += 1;
        }
        assert!(fit.quality.is_accepted());
    }
    assert!(checked >= 50, "{checked}");
}

// Check 5

#[test]
fn m2_06_each_slice_stays_within_its_evaluation_budget() {
    let mut all = essvi::calibrate(&[exact(SHORT, 0.1), exact(LONG, 0.3)]).unwrap();
    all.extend(
        essvi::calibrate(&noisy().into_iter().map(|(s, _, _)| s).collect::<Vec<_>>()).unwrap(),
    );
    all.extend(essvi::calibrate(&f3()).unwrap());
    all.extend(essvi::calibrate(&[w_shaped()]).unwrap());
    let worst = all.iter().map(|f| f.evaluations).max().unwrap();
    eprintln!("m2_06: at most {worst} objective evaluations per slice");
    assert!(worst <= MAX_EVALUATIONS, "{worst}");
}

// Check 6

/// The smile of an even mixture of two lognormals, forwards 15% either
/// side of 100, each at 15% vol: a W, which no eSSVI slice can follow.
/// Bands are half a vol point either side.
fn w_shaped() -> SliceQuotes {
    let (forward, years) = (100.0, 0.1);
    SliceQuotes {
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
    }
}

#[test]
fn m2_06_a_w_shaped_smile_is_rejected() {
    let fit = essvi::calibrate(&[w_shaped()]).unwrap()[0];
    match fit.quality {
        FitQuality::Rejected { rmse, threshold } => {
            eprintln!("m2_06: W-shaped smile rejected, rmse {rmse:.4} against {threshold:.4}");
            assert!(rmse > threshold);
        }
        accepted => panic!("a W-shaped smile was accepted: {accepted:?}"),
    }
}
