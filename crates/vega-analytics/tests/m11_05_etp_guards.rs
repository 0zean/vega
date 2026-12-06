//! Plan unit M11-05: L4's fit guards and the slope drift. Check numbers
//! refer to docs/PLAN.md.
//!
//! Check 5's golden is `fixtures/goldens/slope_synthetic.json`: twenty
//! years of daily log prices whose drift follows a seeded slope series,
//! written by `tools/goldens/generate.py` with each coefficient's
//! tolerance (four standard errors of least squares on that sample).

use vega_analytics::etp::{
    EtpError, EtpFit, EtpModel, SlopeDrift, TRADING_DAYS, UNIT_ROOT_CRITICAL,
    UNIT_ROOT_NOT_REJECTED, fit, fit_slope_drift, slope_proxy, term_structure_proxy,
};
use vega_analytics::history::DailyBars;
use vega_domain::{Bar, Decimal, NaiveDate, Price, TimeDelta};
use vega_quant::paths::{PathSpec, draws};
use vega_testkit::fixtures::fixtures_dir;
use vega_testkit::strategies::symbol;

const DT: f64 = 1.0 / TRADING_DAYS;
/// Two years of trading days.
const TWO_YEARS: usize = 504;

/// `steps` seeded standard normals.
fn normals(seed: u64, steps: usize) -> Vec<f64> {
    draws(
        &PathSpec {
            paths: 1,
            steps,
            years: steps as f64 * DT,
            seed,
            antithetic: false,
        },
        0,
    )
}

/// A random walk in the log price: `days` steps of drift `decay` and
/// volatility `vol`, both per year.
fn random_walk(seed: u64, days: usize, decay: f64, vol: f64) -> Vec<f64> {
    let mut x = 20.0_f64.ln();
    let mut logs = vec![x];
    for z in normals(seed, days) {
        x += decay * DT + vol * DT.sqrt() * z;
        logs.push(x);
    }
    logs
}

fn golden(name: &str) -> serde_json::Value {
    let path = fixtures_dir().join("goldens").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn numbers(value: &serde_json::Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect()
}

fn every_figure_is_finite(fitted: &EtpFit) -> bool {
    let m = &fitted.model;
    [
        m.spot,
        m.decay,
        m.vol,
        m.reversion,
        m.jump_rate,
        m.jump_mean,
        m.deviation,
        fitted.persistence,
        fitted.fitted_persistence,
        fitted.unit_root_statistic,
    ]
    .iter()
    .all(|v| v.is_finite())
}

// Check 1

#[test]
fn m11_05_a_two_year_random_walk_fits_with_no_reversion() {
    let logs = random_walk(1105, TWO_YEARS, -1.0, 0.8);
    let fitted = fit(&logs, DT).unwrap();
    assert_eq!(fitted.reversion_note, Some(UNIT_ROOT_NOT_REJECTED));
    assert_eq!(UNIT_ROOT_NOT_REJECTED, "unit_root_not_rejected");
    assert!(fitted.unit_root_statistic > UNIT_ROOT_CRITICAL);
    // Least squares found a φ under 1, as it does on any walk this short:
    // read as a reversion it would be one the data never showed.
    assert!(fitted.fitted_persistence < 1.0);
    let phantom = -fitted.fitted_persistence.ln() / DT;
    eprintln!(
        "m11_05: random walk: φ {:.5} (a κ of {phantom:.2} if believed), statistic {:.3}",
        fitted.fitted_persistence, fitted.unit_root_statistic
    );
    assert!(phantom > 1.0);

    // The model takes none.
    assert_eq!(fitted.model.reversion, 0.0);
    assert_eq!(fitted.persistence, 1.0);
    // And its decay is the walk's own drift: the whole change over the
    // whole time.
    let years = TWO_YEARS as f64 * DT;
    let drift = (logs[TWO_YEARS] - logs[0]) / years;
    assert!((fitted.model.decay - drift).abs() <= 1e-12);
    assert!(every_figure_is_finite(&fitted));
    // The walk has no jumps, and the fit finds none: its vol is the walk's.
    assert_eq!(fitted.model.jump_rate, 0.0);
    assert_eq!(fitted.model.jump_mean, 0.0);
    assert!(
        (fitted.model.vol / 0.8 - 1.0).abs() <= 0.1,
        "{}",
        fitted.model.vol
    );
}

#[test]
fn m11_05_the_unit_root_test_keeps_its_size_and_its_power() {
    // Of 200 seeded two-year walks, about 5% are taken for reverting.
    let mistaken = (0..200)
        .filter(|seed| {
            let fitted = fit(&random_walk(9_000 + seed, TWO_YEARS, -1.0, 0.8), DT).unwrap();
            fitted.reversion_note.is_none()
        })
        .count();
    eprintln!("m11_05: {mistaken} of 200 random walks were taken for reverting");
    assert!(mistaken <= 20, "{mistaken}");

    // Twenty years of a series that does revert (κ = 6) is not a walk.
    let reverting = golden("etp_synthetic.json");
    let fitted = fit(&numbers(&reverting["log_prices"]), DT).unwrap();
    assert_eq!(fitted.reversion_note, None);
    assert!(fitted.unit_root_statistic < UNIT_ROOT_CRITICAL);
    assert!(fitted.model.reversion > 0.0);
    assert_eq!(fitted.persistence, fitted.fitted_persistence);
}

// Check 2

#[test]
fn m11_05_a_persistence_at_or_below_zero_is_an_error() {
    // A price that zigzags about its trend: each day's deviation is the
    // opposite of the day before's.
    let noise = normals(52, 400);
    let logs: Vec<f64> = (0..400)
        .map(|k| {
            let zig = if k % 2 == 0 { 0.03 } else { -0.03 };
            3.0 - 0.004 * k as f64 + zig + 0.002 * noise[k]
        })
        .collect();
    match fit(&logs, DT) {
        Err(EtpError::NoPersistence { persistence }) => {
            assert!(persistence < 0.0, "{persistence}");
        }
        other => panic!("expected no persistence, got {other:?}"),
    }

    // Independent days about a trend: φ is zero but for chance, on either
    // side. Each fit is an error or a model whose every figure is a number.
    let (mut refused, mut fitted_ok) = (0, 0);
    for seed in 0..60 {
        let noise = normals(700 + seed, 300);
        let logs: Vec<f64> = (0..300)
            .map(|k| 3.0 - 0.004 * k as f64 + 0.02 * noise[k])
            .collect();
        match fit(&logs, DT) {
            Ok(fitted) => {
                fitted_ok += 1;
                assert!(every_figure_is_finite(&fitted), "seed {seed}: {fitted:?}");
                assert!(fitted.fitted_persistence > 0.0);
                assert!(fitted.model.reversion > 0.0);
            }
            Err(EtpError::NoPersistence { persistence }) => {
                refused += 1;
                assert!(persistence <= 0.0);
            }
            Err(other) => panic!("seed {seed}: {other:?}"),
        }
    }
    eprintln!("m11_05: white noise about a trend: {refused} refused, {fitted_ok} fitted");
    assert!(refused > 0 && fitted_ok > 0);
}

// Check 3

fn with_jump_mean(jump_mean: f64) -> EtpModel {
    EtpModel {
        spot: 20.0,
        decay: -1.8,
        vol: 0.9,
        reversion: 5.0,
        jump_rate: 8.0,
        jump_mean,
        deviation: 0.0,
    }
}

#[test]
fn m11_05_a_mean_jump_of_one_or_more_is_refused() {
    let spec = PathSpec {
        paths: 100,
        steps: 21,
        years: 21.0 * DT,
        seed: 3,
        antithetic: false,
    };
    for eta in [1.0, 1.0 + 1e-12, 1.5, 40.0] {
        assert_eq!(
            with_jump_mean(eta).paths(&spec, 1),
            Err(EtpError::JumpTooLarge { jump_mean: eta })
        );
        assert!(with_jump_mean(eta).terminal_log_returns(&spec, 1).is_err());
    }
    // Just under 1 still runs.
    assert!(with_jump_mean(0.999).paths(&spec, 1).is_ok());

    // And a fit that would give one is refused too: a quiet walk with a
    // jump of 1.5 in the log, on average, about one day in twelve.
    let (z, u) = (normals(11, 600), normals(12, 600));
    let mut x = 3.0;
    let mut logs = vec![x];
    for k in 0..600 {
        x += 0.01 * z[k];
        if k % 12 == 5 {
            // An exponential of mean 1.5, from a seeded uniform.
            let uniform = vega_quant::normal::cdf(u[k]).clamp(1e-12, 1.0 - 1e-12);
            x += -1.5 * (1.0 - uniform).ln();
        }
        logs.push(x);
    }
    match fit(&logs, DT) {
        Err(EtpError::JumpTooLarge { jump_mean }) => {
            assert!(jump_mean >= 1.0, "{jump_mean}");
        }
        other => panic!("expected a jump too large, got {other:?}"),
    }
}

// Check 4

/// Daily closes from `start`, each `rate · DT` lower in the log than the
/// last, on consecutive days from 2025-01-01, without those in `missing`.
fn decaying(name: &str, start: f64, rate: f64, days: usize, missing: &[usize]) -> DailyBars {
    let first: NaiveDate = "2025-01-01".parse().unwrap();
    let bars = (0..days)
        .filter(|k| !missing.contains(k))
        .map(|k| {
            let close = start * (rate * DT * k as f64).exp();
            let p = Price::parse(&format!("{close:.12}")).unwrap();
            Bar::new(
                first + TimeDelta::days(k as i64),
                p,
                p,
                p,
                p,
                Decimal::from(1000),
            )
            .unwrap()
        })
        .collect();
    DailyBars::new(symbol(name), bars).unwrap()
}

#[test]
fn m11_05_the_slope_proxy_is_constant_where_the_price_ratio_trends() {
    // The short-term ETP loses 1.8 a year in the log, the mid-term 0.4.
    let (a, b) = (-1.8, -0.4);
    let days = 2 * TWO_YEARS;
    let short = decaying("VIXY", 4_000.0, a, days, &[]);
    let mid = decaying("VIXM", 900.0, b, days, &[]);

    for window in [1, 21, 63] {
        let slopes = slope_proxy(&short, &mid, window);
        assert_eq!(slopes.len(), days - window);
        for (day, slope) in &slopes {
            assert!(
                (slope - (a - b)).abs() <= 1e-6,
                "window {window}, {day}: {slope}"
            );
        }
        // From the first date with a whole window behind it.
        assert_eq!(slopes[0].0, short.bars()[window].date);
    }

    // The price ratio of the same two series falls by a factor of
    // e^(−1.4 × 4) over the four years.
    let ratio = term_structure_proxy(&short, &mid);
    let (first, last): (f64, f64) = (
        ratio[0].1.try_into().unwrap(),
        ratio[ratio.len() - 1].1.try_into().unwrap(),
    );
    let fallen = last / first;
    let want = ((a - b) * (days - 1) as f64 * DT).exp();
    assert!((fallen / want - 1.0).abs() <= 1e-6, "{fallen} vs {want}");
    assert!(fallen < 0.005);

    // So a drift read off the slope is the same on every date.
    let drift = SlopeDrift {
        base: -1.5,
        sensitivity: 1.2,
        neutral: -1.0,
    };
    let slopes = slope_proxy(&short, &mid, 21);
    let (early, late) = (
        drift.decay(slopes[0].1),
        drift.decay(slopes[slopes.len() - 1].1),
    );
    assert!((early - late).abs() <= 1e-6);
    assert!((early - (-1.5 + 1.2 * (a - b + 1.0))).abs() <= 1e-6);
}

#[test]
fn m11_05_the_slope_proxy_follows_the_curve_and_uses_only_common_dates() {
    // The short end loses faster in the second year than in the first.
    let first: NaiveDate = "2025-01-01".parse().unwrap();
    let bar = |k: usize, close: f64| {
        let p = Price::parse(&format!("{close:.12}")).unwrap();
        Bar::new(
            first + TimeDelta::days(k as i64),
            p,
            p,
            p,
            p,
            Decimal::from(1000),
        )
        .unwrap()
    };
    let mut log = 4_000.0_f64.ln();
    let mut bars = Vec::new();
    for k in 0..TWO_YEARS {
        bars.push(bar(k, log.exp()));
        log += if k < 252 { -1.0 } else { -3.0 } * DT;
    }
    let short = DailyBars::new(symbol("VIXY"), bars).unwrap();
    let mid = decaying("VIXM", 900.0, -0.4, TWO_YEARS, &[]);
    let slopes = slope_proxy(&short, &mid, 21);
    assert!((slopes[100].1 - (-0.6)).abs() <= 1e-6);
    assert!((slopes[400].1 - (-2.6)).abs() <= 1e-6);

    // A date one series lacks is no date of the proxy, and the window
    // counts the dates both have.
    let gappy = decaying("VIXM", 900.0, -0.4, 60, &[7, 30]);
    let whole = decaying("VIXY", 4_000.0, -1.8, 60, &[12]);
    let slopes = slope_proxy(&whole, &gappy, 5);
    assert_eq!(slopes.len(), 57 - 5);
    let days: Vec<NaiveDate> = slopes.iter().map(|(d, _)| *d).collect();
    for k in [7, 12, 30] {
        assert!(!days.contains(&(first + TimeDelta::days(k))));
    }
    // Too few common dates for one window: nothing.
    assert!(slope_proxy(&whole, &gappy, 57).is_empty());
}

// Check 5

#[test]
fn m11_05_a_slope_sensitivity_fitted_to_seeded_data_is_recovered() {
    let golden = golden("slope_synthetic.json");
    let (logs, slopes) = (numbers(&golden["log_prices"]), numbers(&golden["slopes"]));
    assert_eq!(logs.len(), 5041);
    assert_eq!(slopes.len(), 5041);
    assert!((golden["dt"].as_f64().unwrap() - DT).abs() <= 1e-12);

    let fitted = fit_slope_drift(&logs, &slopes, DT).unwrap();
    assert_eq!(fitted.returns, 5040);
    let truth = |name: &str| golden["true"][name].as_f64().unwrap();
    let allowed = |name: &str| golden["tolerance"][name].as_f64().unwrap();
    for (name, value, error) in [
        ("base", fitted.drift.base, fitted.base_error),
        (
            "sensitivity",
            fitted.drift.sensitivity,
            fitted.sensitivity_error,
        ),
    ] {
        let off = value - truth(name);
        eprintln!(
            "m11_05: {name}: fitted {value:.4}, true {}, error {off:+.4} (allowed {:.4}, own SE {error:.4})",
            truth(name),
            allowed(name)
        );
        assert!(off.abs() <= allowed(name), "{name}: {value}");
        // The fit's own standard error is the one the tolerance is four of.
        assert!((4.0 * error / allowed(name) - 1.0).abs() <= 0.05);
    }
    // The tolerance is tight enough to tell the sensitivity from none.
    assert!(allowed("sensitivity") < 0.5 * truth("sensitivity"));
    assert!((fitted.drift.neutral - truth("neutral")).abs() <= 1e-9);
    // At the neutral slope the drift is the base.
    assert_eq!(fitted.drift.decay(fitted.drift.neutral), fitted.drift.base);
}

#[test]
fn m11_05_the_slope_fit_refuses_what_it_cannot_fit() {
    let logs = random_walk(5, 100, -1.0, 0.5);
    let flat = vec![-0.8; logs.len()];
    assert_eq!(fit_slope_drift(&logs, &flat, DT), Err(EtpError::Degenerate));
    assert_eq!(
        fit_slope_drift(&logs, &flat[1..], DT),
        Err(EtpError::Mismatched)
    );
    assert!(matches!(
        fit_slope_drift(&logs[..30], &flat[..30], DT),
        Err(EtpError::TooShort { .. })
    ));
    let mut bad = normals(6, logs.len());
    bad[40] = f64::NAN;
    assert_eq!(fit_slope_drift(&logs, &bad, DT), Err(EtpError::BadPrices));
}
