//! Plan unit M3-05: the HAR realised-vol forecast. Check numbers refer to
//! docs/PLAN.md. Check 1's dataset and coefficients come from
//! `tools/goldens/generate.py` (`m3_05` in `fixtures/goldens/anchors.json`).

use vega_quant::har::{Har, HarError, MIN_DAYS, MONTH, forecast_at};
use vega_quant::paths::Normals;
use vega_testkit::fixtures::anchors;

/// The model the synthetic series is drawn from, in percent squared: its
/// long-run variance is 0.10 / (1 − 0.90) = 1.00, a 1% day.
const TRUE: Har = Har {
    intercept: 0.10,
    daily: 0.35,
    weekly: 0.30,
    monthly: 0.25,
};

/// `days` of variance from `model`, each day its forecast times lognormal
/// noise of mean one (σ = 0.5), after a 500-day burn-in.
fn synthetic(model: Har, days: usize, seed: u64) -> Vec<f64> {
    let mut normals = Normals::new(seed, 0);
    let sigma = 0.5;
    let mut rv = vec![1.0; MONTH];
    while rv.len() < days + 500 + MONTH {
        let mean = model.next(&rv);
        let noise = (sigma * normals.next_normal() - 0.5 * sigma * sigma).exp();
        rv.push(mean * noise);
    }
    rv.split_off(rv.len() - days)
}

// Check 1

#[test]
fn m3_05_the_hand_dataset_gives_the_golden_coefficients() {
    let a = anchors();
    let rv = a.numbers("m3_05.rv");
    let fit = Har::fit(&rv).unwrap();
    for (got, key) in [
        (fit.intercept, "intercept"),
        (fit.daily, "daily"),
        (fit.weekly, "weekly"),
        (fit.monthly, "monthly"),
    ] {
        let want = a.number(&format!("m3_05.{key}"));
        assert!((got - want).abs() <= 1e-10, "{key}: {got} vs {want}");
    }
    // The same series in raw daily variance (1e-4 per percent squared)
    // gives the same slopes and a scaled intercept: the fit does not lean
    // on the units.
    let raw: Vec<f64> = rv.iter().map(|v| v * 1e-4).collect();
    let scaled = Har::fit(&raw).unwrap();
    assert!((scaled.daily - fit.daily).abs() <= 1e-9);
    assert!((scaled.weekly - fit.weekly).abs() <= 1e-9);
    assert!((scaled.monthly - fit.monthly).abs() <= 1e-9);
    assert!((scaled.intercept * 1e4 - fit.intercept).abs() <= 1e-8);
}

// Check 2

/// One series' fit errs by about 0.07 on the weekly coefficient (its RMS
/// over seeds; the regressors are collinear and the noise heteroskedastic),
/// so the check averages 20 series: that tests that the fit recovers the
/// process, with about three standard errors of margin.
#[test]
fn m3_05_synthetic_har_series_give_back_their_coefficients() {
    let fits: Vec<Har> = (0..20)
        .map(|i| Har::fit(&synthetic(TRUE, 2_000, 20261129 + i)).unwrap())
        .collect();
    let average = |f: fn(&Har) -> f64| fits.iter().map(f).sum::<f64>() / fits.len() as f64;
    let mean = Har {
        intercept: average(|h| h.intercept),
        daily: average(|h| h.daily),
        weekly: average(|h| h.weekly),
        monthly: average(|h| h.monthly),
    };
    eprintln!("m3_05: averaged over 20 series of 2,000 days, {mean:?}");
    for (got, want, name) in [
        (mean.intercept, TRUE.intercept, "intercept"),
        (mean.daily, TRUE.daily, "daily"),
        (mean.weekly, TRUE.weekly, "weekly"),
        (mean.monthly, TRUE.monthly, "monthly"),
    ] {
        assert!((got - want).abs() <= 0.05, "{name}: {got} vs {want}");
    }
}

// Check 3

#[test]
fn m3_05_the_h_day_forecast_is_the_sum_of_daily_forecasts() {
    let rv = synthetic(TRUE, 300, 5);
    let model = Har::fit(&rv).unwrap();
    for horizon in [1, 5, 21, 63] {
        let daily = model.daily_forecasts(&rv, horizon);
        assert_eq!(daily.len(), horizon);
        assert_eq!(model.forecast(&rv, horizon), daily.iter().sum::<f64>());
        assert_eq!(daily[0], model.next(&rv));
    }
    // Each day's forecast feeds the next: day two is the model on the
    // history plus day one's forecast.
    let daily = model.daily_forecasts(&rv, 2);
    let mut extended = rv.clone();
    extended.push(daily[0]);
    assert_eq!(daily[1], model.next(&extended));
    // Far out, the daily forecast settles at the long-run variance.
    let long_run = model.intercept / (1.0 - model.daily - model.weekly - model.monthly);
    let far = *model.daily_forecasts(&rv, 2_000).last().unwrap();
    assert!(
        (far - long_run).abs() <= 1e-9 * long_run,
        "{far} vs {long_run}"
    );
}

// Check 4

#[test]
fn m3_05_data_after_t_cannot_reach_the_forecast_at_t() {
    let rv = synthetic(TRUE, 400, 11);
    let t = 250;
    let before = forecast_at(&rv, t, 21).unwrap();
    let mut changed = rv.clone();
    for v in &mut changed[t + 1..] {
        *v *= 3.0;
    }
    changed.truncate(320);
    let after = forecast_at(&changed, t, 21).unwrap();
    assert_eq!(before.to_bits(), after.to_bits());
    // A change on day t itself does reach it.
    let mut today = rv.clone();
    today[t] *= 3.0;
    assert_ne!(forecast_at(&today, t, 21).unwrap(), before);
}

#[test]
fn m3_05_too_little_or_bad_data_is_refused() {
    let short = vec![1.0; MIN_DAYS - 1];
    assert_eq!(
        Har::fit(&short),
        Err(HarError::TooShort {
            need: MIN_DAYS,
            got: MIN_DAYS - 1
        })
    );
    let mut bad = vec![1.0; 100];
    bad[50] = -0.1;
    assert_eq!(Har::fit(&bad), Err(HarError::BadVariance));
    // A constant series leaves the slopes undetermined.
    assert_eq!(Har::fit(&[1.0; 100]), Err(HarError::Singular));
}
