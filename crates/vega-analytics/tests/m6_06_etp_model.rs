//! Plan unit M6-06: L4, the volatility-ETP model. Check numbers refer to
//! docs/PLAN.md.
//!
//! Check 4's golden is `fixtures/goldens/etp_synthetic.json`: twenty years
//! of daily log prices simulated by `tools/goldens/generate.py` from known
//! parameters, with each parameter's tolerance (four times the fit's RMS
//! error over 40 seeded series of that length).

use vega_analytics::etp::{EtpModel, SlopeDrift, TRADING_DAYS, fit, term_structure_proxy};
use vega_analytics::history::DailyBars;
use vega_domain::{Bar, Decimal, NaiveDate, Price};
use vega_quant::paths::{Gbm, PathSpec, Summary, simulate};
use vega_testkit::fixtures::fixtures_dir;
use vega_testkit::strategies::symbol;

fn spec(paths: usize, steps: usize, years: f64, seed: u64, antithetic: bool) -> PathSpec {
    PathSpec {
        paths,
        steps,
        years,
        seed,
        antithetic,
    }
}

/// UVXY-like: steep decay, fast-reverting spikes.
fn uvxy_like(jump_rate: f64) -> EtpModel {
    EtpModel {
        spot: 20.0,
        decay: -1.8,
        vol: 0.9,
        reversion: 5.0,
        jump_rate,
        jump_mean: 0.2,
        deviation: 0.0,
    }
}

// Check 1

#[test]
fn m6_06_without_jumps_or_reversion_the_paths_are_gbms() {
    // decay −0.5 = GBM drift −0.375 less σ²/2 = 0.125, all exact in binary.
    let etp = EtpModel {
        spot: 20.0,
        decay: -0.5,
        vol: 0.5,
        reversion: 0.0,
        jump_rate: 0.0,
        jump_mean: 0.2,
        deviation: 0.0,
    };
    let gbm = Gbm {
        spot: 20.0,
        drift: -0.375,
        vol: 0.5,
    };
    for spec in [
        spec(2_000, 30, 30.0 / 365.0, 42, false),
        spec(2_000, 252, 1.0, 7, true),
    ] {
        for threads in [1, 4] {
            let ours = etp.paths(&spec, threads).unwrap();
            let theirs = simulate(&gbm, &spec, threads).unwrap();
            assert_eq!(ours, theirs, "{spec:?} on {threads} threads");
            assert_eq!(Summary::of(ours.terminal()), Summary::of(theirs.terminal()));
        }
    }
}

// Check 2

#[test]
fn m6_06_with_decay_d_the_mean_log_return_over_t_is_d_t() {
    let years = 0.25;
    for jump_rate in [0.0, 8.0] {
        let model = uvxy_like(jump_rate);
        let returns = model
            .terminal_log_returns(&spec(100_000, 63, years, 11, false), 8)
            .unwrap();
        let summary = Summary::of(returns.iter().copied());
        let expected = model.decay * years;
        let error = summary.mean_error();
        eprintln!(
            "m6_06: jumps {jump_rate}/yr: mean log return {:.5} against {expected} (SE {error:.5})",
            summary.mean
        );
        assert!(
            (summary.mean - expected).abs() <= 4.0 * error,
            "{} against {expected}, SE {error}",
            summary.mean
        );
    }
}

// Check 3

fn skewness(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let m2 = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    let m3 = values.iter().map(|v| (v - mean).powi(3)).sum::<f64>() / n;
    m3 / m2.powf(1.5)
}

#[test]
fn m6_06_with_jumps_on_terminal_skewness_is_positive() {
    let paths = 100_000;
    let se = (6.0 / paths as f64).sqrt();
    let horizon = spec(paths, 30, 30.0 / 365.0, 23, false);
    let with = skewness(&uvxy_like(8.0).terminal_log_returns(&horizon, 8).unwrap());
    let without = skewness(&uvxy_like(0.0).terminal_log_returns(&horizon, 8).unwrap());
    eprintln!("m6_06: log-return skewness {with:.4} with jumps, {without:.4} without (SE {se:.4})");
    assert!(with > 4.0 * se, "{with}");
    assert!(without.abs() <= 4.0 * se, "{without}");

    // Jumps draw from their own streams: still the same paths on any
    // number of threads.
    let small = spec(500, 30, 30.0 / 365.0, 5, false);
    assert_eq!(
        uvxy_like(8.0).paths(&small, 1).unwrap(),
        uvxy_like(8.0).paths(&small, 8).unwrap()
    );
}

// Check 4

#[test]
fn m6_06_parameters_fitted_to_seeded_synthetic_data_are_recovered() {
    let path = fixtures_dir().join("goldens/etp_synthetic.json");
    let golden: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let logs: Vec<f64> = golden["log_prices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(logs.len(), 5041);
    // Goldens are written to 12 decimals: the step is a trading day.
    let dt = 1.0 / TRADING_DAYS;
    assert!((golden["dt"].as_f64().unwrap() - dt).abs() <= 1e-12);

    let fitted = fit(&logs, dt).unwrap().model;
    let (truth, tolerance) = (&golden["true"], &golden["tolerance"]);
    let got = [
        ("decay", fitted.decay),
        ("vol", fitted.vol),
        ("reversion", fitted.reversion),
        ("jump_rate", fitted.jump_rate),
        ("jump_mean", fitted.jump_mean),
    ];
    for (name, value) in got {
        let true_value = truth[name].as_f64().unwrap();
        let allowed = tolerance[name].as_f64().unwrap();
        let error = if name == "decay" {
            value - true_value
        } else {
            value / true_value - 1.0
        };
        eprintln!(
            "m6_06: {name}: fitted {value:.4}, true {true_value}, error {error:+.4} (allowed {allowed})"
        );
        assert!(
            error.abs() <= allowed,
            "{name}: {value} against {true_value}"
        );
    }
    // The fit carries today's price.
    assert!((fitted.spot.ln() - logs[logs.len() - 1]).abs() <= 1e-12);
}

// Check 5

fn bars(rows: &[(&str, &str)]) -> DailyBars {
    let bars = rows
        .iter()
        .map(|(day, close)| {
            let p = Price::parse(close).unwrap();
            Bar::new(day.parse().unwrap(), p, p, p, p, Decimal::from(1000)).unwrap()
        })
        .collect();
    DailyBars::new(symbol("VIXY"), bars).unwrap()
}

#[test]
fn m6_06_the_term_structure_proxy_is_the_ratio_of_the_two_series() {
    // The short-term series misses Nov 19, the mid-term one Nov 17.
    let short = bars(&[
        ("2026-11-16", "15.37"),
        ("2026-11-17", "15.12"),
        ("2026-11-18", "16.48"),
        ("2026-11-20", "14.97"),
    ]);
    let mid = bars(&[
        ("2026-11-16", "31.20"),
        ("2026-11-18", "31.95"),
        ("2026-11-19", "31.40"),
        ("2026-11-20", "30.88"),
    ]);
    let proxy = term_structure_proxy(&short, &mid);
    let expected: Vec<(NaiveDate, Decimal)> = [
        ("2026-11-16", "15.37", "31.20"),
        ("2026-11-18", "16.48", "31.95"),
        ("2026-11-20", "14.97", "30.88"),
    ]
    .iter()
    .map(|(day, a, b)| {
        let (a, b): (Decimal, Decimal) = (a.parse().unwrap(), b.parse().unwrap());
        (day.parse().unwrap(), a / b)
    })
    .collect();
    assert_eq!(proxy, expected);
    // Exactly the ratio: multiplying back gives the short close to within
    // Decimal's last digit.
    let back = proxy[0].1 * Decimal::new(3120, 2);
    assert!((back - Decimal::new(1537, 2)).abs() < Decimal::new(1, 25));

    // The drift reads a slope (since M11-05 the one built from relative
    // returns, not this ratio): at neutral, the base decay.
    let drift = SlopeDrift {
        base: -1.5,
        sensitivity: 2.0,
        neutral: -0.5,
    };
    assert_eq!(drift.decay(-0.5), -1.5);
    assert!(drift.decay(-0.55) < -1.5, "steeper contango, faster decay");
}
