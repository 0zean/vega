//! Plan unit M3-06: L2, filtered historical simulation. Check numbers refer
//! to docs/PLAN.md. Check 1's inputs and quantiles come from
//! `tools/goldens/generate.py` (`m3_06` in `fixtures/goldens/anchors.json`),
//! which replays the bootstrap with its own port of the M3-01 generator.

use vega_analytics::distribution::{Lognormal, TerminalDistribution, ks_distance};
use vega_analytics::historical::{
    Drift, FilteredHistory, HistoricalError, HistoricalModel, Innovations, Residuals, TRADING_DAYS,
    order_index,
};
use vega_quant::har::{Har, MONTH};
use vega_quant::paths::{Normals, Summary};
use vega_testkit::fixtures::anchors;

/// The process the synthetic returns come from: daily variance follows HAR
/// with a long-run variance of 0.00001 / (1 − 0.90) = 1e-4, a 1% day.
const PROCESS: Har = Har {
    intercept: 1e-5,
    daily: 0.35,
    weekly: 0.30,
    monthly: 0.25,
};

/// `days` of log returns: each day's variance is the process's forecast
/// from the squared returns so far, and its shock n − 0.2·(n² − 1) for a
/// standard normal n, left-skewed with mean zero. 500 days of burn-in.
fn synthetic_returns(days: usize, seed: u64) -> Vec<f64> {
    let mut normals = Normals::new(seed, 0);
    let mut rv = vec![1e-4; MONTH];
    let mut returns = Vec::new();
    while returns.len() < days + 500 {
        let variance = PROCESS.next(&rv);
        let n = normals.next_normal();
        let r = variance.sqrt() * (n - 0.2 * (n * n - 1.0));
        rv.push(r * r);
        returns.push(r);
    }
    returns.split_off(500)
}

fn history() -> FilteredHistory {
    FilteredHistory::from_returns(&synthetic_returns(2_000, 20261129)).unwrap()
}

// Check 1

#[test]
fn m3_06_seeded_terminal_quantiles_equal_the_golden_bitwise() {
    let a = anchors();
    let residuals = Residuals::standardised(&a.bits("m3_06.raw_residuals")).unwrap();
    let spot = a.number("m3_06.spot");
    // As of M11-04 the golden is the simulation with variance feedback.
    let [intercept, daily, weekly, monthly] = a.bits("m3_06.model")[..] else {
        panic!("a HAR model has four coefficients")
    };
    let model = HistoricalModel::with_feedback(
        spot,
        Drift::Log(f64::from_bits(a.integer("m3_06.drift"))),
        Har {
            intercept,
            daily,
            weekly,
            monthly,
        },
        &a.bits("m3_06.recent"),
        a.integer("m3_06.days") as usize,
        Innovations::Bootstrap(residuals),
    )
    .unwrap();
    let seed = a.integer("m3_06.seed");
    let paths = a.integer("m3_06.paths") as usize;

    let terminal = model.terminal_log_returns(seed, paths);
    for (got, want) in terminal.iter().zip(a.bits("m3_06.first_paths")) {
        assert_eq!(got.to_bits(), want.to_bits(), "{got} vs {want}");
    }
    let l2 = model.distribution(seed, paths).unwrap();
    let percents = a.numbers("m3_06.percents");
    let golden = a.bits("m3_06.log_quantiles");
    for (percent, want) in percents.iter().zip(golden) {
        let p = percent / 100.0;
        let got = l2.log_returns()[order_index(p, paths)];
        assert_eq!(got.to_bits(), want.to_bits(), "{percent}%: {got} vs {want}");
        assert_eq!(l2.quantile(p).to_bits(), (spot * libm::exp(want)).to_bits());
    }

    // Price paths carry the same draws, on any number of threads.
    let one = model.paths(seed, 101, 1).unwrap();
    let eight = model.paths(seed, 101, 8).unwrap();
    assert_eq!(one, eight);
    for (price, r) in one.terminal().zip(model.terminal_log_returns(seed, 101)) {
        assert_eq!(price.to_bits(), (spot * libm::exp(r)).to_bits());
    }
    assert_eq!(one.path(0)[0], spot);
    assert_eq!(one.path(0).len(), 11);
}

// Check 2

#[test]
fn m3_06_standardised_residuals_have_mean_zero_and_variance_one() {
    let returns = synthetic_returns(2_000, 20261129);
    let history = FilteredHistory::from_returns(&returns).unwrap();
    let z = history.residuals().values();
    assert_eq!(z.len(), returns.len() - MONTH);
    let n = z.len() as f64;
    let mean = z.iter().sum::<f64>() / n;
    let variance = z.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
    eprintln!(
        "m3_06: residual mean {mean:e}, variance − 1 {:e}",
        variance - 1.0
    );
    assert!(mean.abs() <= 1e-12);
    assert!((variance - 1.0).abs() <= 1e-12);

    // Each day's variance is the fitted model's forecast from the squared
    // returns before it, and its residual that day's return over the root
    // of it, before standardising.
    let rv: Vec<f64> = returns.iter().map(|r| r * r).collect();
    let model = history.model();
    for (k, v) in history.conditional_variances().iter().enumerate() {
        assert_eq!(*v, model.next(&rv[..MONTH + k]));
    }
    let raw: Vec<f64> = returns[MONTH..]
        .iter()
        .zip(history.conditional_variances())
        .map(|(r, v)| r / v.sqrt())
        .collect();
    assert_eq!(history.residuals(), &Residuals::standardised(&raw).unwrap());
    // The filter keeps the shocks' left skew.
    let skew = z.iter().map(|v| v * v * v).sum::<f64>() / n;
    assert!(skew < -0.3, "{skew}");
}

// Check 3

#[test]
fn m3_06_with_normal_residuals_the_terminal_price_is_the_lognormal() {
    let variances = history().forecast_variances(21);
    let (spot, drift) = (100.0, 0.05);
    let model = HistoricalModel::new(spot, drift, &variances, Innovations::Normal).unwrap();
    let years = 21.0 / TRADING_DAYS;
    let total: f64 = variances.iter().sum();
    let lognormal =
        Lognormal::new(spot * (drift * years).exp(), (total / years).sqrt(), years).unwrap();
    let prices: Vec<f64> = model
        .terminal_log_returns(7, 100_000)
        .iter()
        .map(|r| spot * r.exp())
        .collect();
    let distance = ks_distance(&lognormal, &prices);
    eprintln!("m3_06: KS distance to the lognormal {distance:.4}");
    assert!(distance < 0.01);
}

// Check 4

#[test]
fn m3_06_terminal_log_variance_is_the_sum_of_forecast_variances() {
    let history = history();
    for days in [1, 5, 21] {
        let model = HistoricalModel::from_history(&history, 100.0, 0.0, days).unwrap();
        let forecast: f64 = history.forecast_variances(days).iter().sum();
        assert_eq!(model.total_variance(), forecast);
        let returns = model.terminal_log_returns(31, 100_000);
        let summary = Summary::of(returns.iter().copied());
        let gap = (summary.variance - forecast) / summary.variance_error();
        eprintln!(
            "m3_06: {days} days, variance {:+.2} SE from the forecast",
            gap
        );
        assert!(gap.abs() <= 4.0);
    }
}

#[test]
fn m3_06_the_distribution_is_a_proper_one() {
    let model = HistoricalModel::from_history(&history(), 100.0, 0.0, 21).unwrap();
    let l2 = model.distribution(3, 20_000).unwrap();
    // The kernel density integrates to one (Simpson's rule in log price).
    let (lo, hi) = (
        l2.quantile(0.0001).ln() - 0.2,
        l2.quantile(0.9999).ln() + 0.2,
    );
    let steps = 400;
    let h = (hi - lo) / steps as f64;
    let mass: f64 = (0..=steps)
        .map(|i| {
            let y = lo + i as f64 * h;
            let w = if i == 0 || i == steps {
                1.0
            } else if i % 2 == 1 {
                4.0
            } else {
                2.0
            };
            w * l2.pdf(y.exp()) * y.exp()
        })
        .sum::<f64>()
        * h
        / 3.0;
    assert!((mass - 1.0).abs() <= 1e-3, "{mass}");
    // The cdf and quantiles are the sample's own.
    for p in [0.05, 0.5, 0.95] {
        let x = l2.quantile(p);
        assert!(l2.cdf(x) >= p && l2.cdf(x * (1.0 - 1e-12)) < p);
    }
    assert_eq!(l2.cdf(0.0), 0.0);
    assert_eq!(l2.pdf(-1.0), 0.0);
    assert_eq!(l2.sample(3, 5), l2.sample(3, 5));
    assert!(l2.mean() > 90.0 && l2.mean() < 110.0);
}

#[test]
fn m3_06_bad_inputs_are_refused() {
    assert_eq!(
        FilteredHistory::from_returns(&[0.01, f64::NAN, 0.02]),
        Err(HistoricalError::BadReturn)
    );
    assert!(matches!(
        FilteredHistory::from_returns(&[0.01; 10]),
        Err(HistoricalError::HistoryTooShort { need: 250, got: 10 })
    ));
    assert_eq!(
        Residuals::standardised(&[1.0, 1.0, 1.0]),
        Err(HistoricalError::FlatResiduals)
    );
    let normal = || Innovations::Normal;
    assert_eq!(
        HistoricalModel::new(0.0, 0.0, &[1e-4], normal()),
        Err(HistoricalError::BadSpot)
    );
    assert_eq!(
        HistoricalModel::new(100.0, 0.0, &[], normal()),
        Err(HistoricalError::BadVariances)
    );
    assert_eq!(
        HistoricalModel::new(100.0, 0.0, &[1e-4, 0.0], normal()),
        Err(HistoricalError::BadVariances)
    );
    let model = HistoricalModel::new(100.0, 0.0, &[1e-4], normal()).unwrap();
    assert_eq!(
        model.distribution(1, 1).map(|_| ()),
        Err(HistoricalError::TooFewPaths)
    );
}
