//! Plan unit M11-04: L2's drift, variance feedback and guarded HAR. Check
//! numbers refer to docs/PLAN.md. Check 5 (the regenerated golden) is
//! `m3_06_seeded_terminal_quantiles_equal_the_golden_bitwise`.
//!
//! The synthetic data are M3-06's: daily variance follows a HAR process
//! with a long-run level of 1e-4, a 1% day, and left-skewed shocks. "The
//! generator" below is that process carried on from where a history ends,
//! with its true coefficients and its true shocks.

use vega_analytics::historical::{
    DRIFT_HALF_T, Drift, FilteredHistory, HISTORY_TOO_SHORT, HistoricalError, HistoricalModel,
    Innovations, MIN_RETURNS, TRADING_DAYS,
};
use vega_analytics::history::DailyBars;
use vega_domain::{Bar, Decimal, NaiveDate, Price, TimeDelta};
use vega_quant::har::{Har, MAX_PERSISTENCE, MONTH};
use vega_quant::paths::{Normals, Summary};
use vega_testkit::strategies::symbol;

const PROCESS: Har = Har {
    intercept: 1e-5,
    daily: 0.35,
    weekly: 0.30,
    monthly: 0.25,
};

/// A standard normal skewed to the left, with mean 0 and variance 1.
fn shock(n: f64) -> f64 {
    (n - 0.2 * (n * n - 1.0)) / (1.0_f64 + 2.0 * 0.2 * 0.2).sqrt()
}

/// `days` of the process's log returns after 500 of burn-in.
fn synthetic_returns(days: usize, seed: u64) -> Vec<f64> {
    let mut normals = Normals::new(seed, 0);
    let mut rv = vec![1e-4; MONTH];
    let mut returns = Vec::new();
    while returns.len() < days + 500 {
        let r = PROCESS.next(&rv).sqrt() * shock(normals.next_normal());
        rv.push(r * r);
        returns.push(r);
    }
    returns.split_off(500)
}

/// The process carried on for `days` after `returns`, `paths` times: each
/// path's total log return.
fn generator(returns: &[f64], days: usize, paths: usize, seed: u64) -> Vec<f64> {
    let recent: Vec<f64> = returns[returns.len() - MONTH..]
        .iter()
        .map(|r| r * r)
        .collect();
    (0..paths)
        .map(|path| {
            let mut normals = Normals::new(seed, path as u64);
            let mut window = recent.clone();
            let mut total = 0.0;
            for _ in 0..days {
                let r = PROCESS.next(&window).sqrt() * shock(normals.next_normal());
                total += r;
                window.rotate_left(1);
                window[MONTH - 1] = r * r;
            }
            total
        })
        .collect()
}

/// Excess kurtosis of `values`, and its standard error from the spread of
/// the figure across fifty equal batches.
fn excess_kurtosis(values: &[f64]) -> (f64, f64) {
    let kurtosis = |v: &[f64]| {
        let n = v.len() as f64;
        let mean = v.iter().sum::<f64>() / n;
        let m2 = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
        let m4 = v.iter().map(|x| (x - mean).powi(4)).sum::<f64>() / n;
        m4 / (m2 * m2) - 3.0
    };
    let batches: Vec<f64> = values.chunks(values.len() / 50).map(kurtosis).collect();
    let n = batches.len() as f64;
    let mean = batches.iter().sum::<f64>() / n;
    let spread = batches.iter().map(|k| (k - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (kurtosis(values), (spread / n).sqrt())
}

const HISTORY_DAYS: usize = 20_000;
const PATHS: usize = 200_000;

fn long_history() -> (Vec<f64>, FilteredHistory) {
    let returns = synthetic_returns(HISTORY_DAYS, 20261206);
    let history = FilteredHistory::from_returns(&returns).unwrap();
    (returns, history)
}

// Check 1

#[test]
fn m11_04_feedback_gives_the_generators_kurtosis_and_fixed_variances_too_little() {
    let (returns, history) = long_history();
    let (truth, truth_error) = excess_kurtosis(&generator(&returns, 21, PATHS, 7));

    let l2 = HistoricalModel::from_history(&history, 100.0, 0.0, 21).unwrap();
    let (ours, our_error) = excess_kurtosis(&l2.terminal_log_returns(11, PATHS));
    let gap = (ours - truth) / truth_error.hypot(our_error);
    eprintln!(
        "m11_04: 21-day excess kurtosis {ours:.3} ± {our_error:.3} against the generator's {truth:.3} ± {truth_error:.3} ({gap:+.2} SE)"
    );
    assert!(gap.abs() <= 4.0);
    // Clustering is what fattens a month's tails: it is well above zero.
    assert!(truth > 0.3, "{truth}");

    // The method before M11-04: the same residuals on the forecast path of
    // variances, which no draw can move.
    let fixed = HistoricalModel::new(
        100.0,
        0.0,
        &history.forecast_variances(21),
        Innovations::Bootstrap(history.residuals().clone()),
    )
    .unwrap();
    let (before, before_error) = excess_kurtosis(&fixed.terminal_log_returns(11, PATHS));
    let short = (before - truth) / truth_error.hypot(before_error);
    eprintln!("m11_04: with fixed variances {before:.3} ± {before_error:.3} ({short:+.2} SE)");
    assert!(short < -4.0);
}

// Check 2

#[test]
fn m11_04_the_h_day_variance_matches_the_generators() {
    let (returns, history) = long_history();
    for days in [1, 5, 21, 63] {
        let truth = Summary::of(generator(&returns, days, PATHS, 7).into_iter());
        let l2 = HistoricalModel::from_history(&history, 100.0, 0.0, days).unwrap();
        let ours = Summary::of(l2.terminal_log_returns(11, PATHS).into_iter());
        let gap =
            (ours.variance - truth.variance) / truth.variance_error().hypot(ours.variance_error());
        eprintln!(
            "m11_04: {days} days, variance {:.4e} against {:.4e} ({gap:+.2} SE)",
            ours.variance, truth.variance
        );
        assert!(gap.abs() <= 4.0);
        // And it is the sum of the forecasts fed back in, as before.
        let forecast: f64 = history.forecast_variances(days).iter().sum();
        assert_eq!(l2.total_variance(), forecast);
        assert!(((ours.variance - forecast) / ours.variance_error()).abs() <= 4.0);
    }
}

// Check 3

#[test]
fn m11_04_one_return_of_forty_percent_leaves_every_variance_positive() {
    for seed in 0..20 {
        let mut returns = synthetic_returns(1_500, 300 + seed);
        let at = 400 + 50 * seed as usize;
        returns[at] = 0.40;
        let history = FilteredHistory::from_returns(&returns).unwrap();
        let model = history.model();
        let slopes = [model.daily, model.weekly, model.monthly];
        assert!(slopes.iter().all(|b| *b >= 0.0), "{model:?}");
        assert!(model.intercept > 0.0, "{model:?}");
        assert!(model.persistence() < 1.0, "{model:?}");
        assert!(model.persistence() <= MAX_PERSISTENCE + 1e-12, "{model:?}");
        assert!(history.conditional_variances().iter().all(|v| *v > 0.0));
        assert!(
            history
                .forecast_variances(252)
                .iter()
                .all(|v| *v > 0.0 && v.is_finite())
        );
        // The residual of the day itself is a number, however large.
        assert!(history.residuals().values().iter().all(|z| z.is_finite()));
        // And it simulates.
        let l2 = HistoricalModel::from_history(&history, 100.0, 0.0, 21).unwrap();
        assert!(
            l2.terminal_log_returns(1, 200)
                .iter()
                .all(|r| r.is_finite())
        );
    }

    // What the guard is for: on some of these the plain fit has a slope
    // below zero or a forecast of nothing.
    let unguarded_fails = (0..20).any(|seed| {
        let mut returns = synthetic_returns(1_500, 300 + seed);
        returns[400 + 50 * seed as usize] = 0.40;
        let rv: Vec<f64> = returns.iter().map(|r| r * r).collect();
        let plain = Har::fit(&rv).unwrap();
        [plain.daily, plain.weekly, plain.monthly]
            .iter()
            .any(|b| *b < 0.0)
            || (MONTH..rv.len()).any(|t| plain.next(&rv[..t]) <= 0.0)
    });
    assert!(unguarded_fails);
}

#[test]
fn m11_04_the_guarded_fit_recovers_the_process_better_than_plain_least_squares() {
    let returns = synthetic_returns(HISTORY_DAYS, 20261206);
    let rv: Vec<f64> = returns.iter().map(|r| r * r).collect();
    let (plain, guarded) = (Har::fit(&rv).unwrap(), Har::fit_guarded(&rv).unwrap());
    // Squared returns this fat-tailed leave plain least squares to its few
    // largest days. Weighting each day by one over its fitted variance
    // does not, and lands on the process's own coefficients.
    let miss = |model: &Har| {
        [
            model.intercept / PROCESS.intercept - 1.0,
            model.daily - PROCESS.daily,
            model.weekly - PROCESS.weekly,
            model.monthly - PROCESS.monthly,
        ]
        .iter()
        .fold(0.0_f64, |worst, gap| worst.max(gap.abs()))
    };
    eprintln!("m11_04: plain {plain:?}, guarded {guarded:?}");
    assert!(miss(&guarded) < 0.05, "{guarded:?}");
    assert!(miss(&plain) > 2.0 * miss(&guarded), "{plain:?}");
    assert!((guarded.persistence() - PROCESS.persistence()).abs() < 0.02);

    // A unit-root series is held to the cap, at the sample's own level.
    let mut level = 1e-4_f64;
    let mut normals = Normals::new(5, 0);
    let wandering: Vec<f64> = (0..3_000)
        .map(|_| {
            level *= (0.05 * normals.next_normal()).exp();
            level
        })
        .collect();
    let held = Har::fit_guarded(&wandering).unwrap();
    assert!(Har::fit(&wandering).unwrap().persistence() > MAX_PERSISTENCE);
    assert!((held.persistence() - MAX_PERSISTENCE).abs() < 1e-12);
    let mean = wandering.iter().sum::<f64>() / wandering.len() as f64;
    assert!((held.long_run() - mean).abs() <= 1e-9 * mean);
}

// Check 4

#[test]
fn m11_04_with_a_drift_d_the_mean_log_return_is_d_times_t() {
    let (_, history) = long_history();
    for (d, days) in [(-0.60, 21), (0.25, 63), (0.0, 5)] {
        let model = HistoricalModel::with_feedback(
            100.0,
            Drift::Log(d),
            *history.model(),
            history.proxies(),
            days,
            Innovations::Bootstrap(history.residuals().clone()),
        )
        .unwrap();
        let summary = Summary::of(model.terminal_log_returns(3, PATHS).into_iter());
        let want = d * days as f64 / TRADING_DAYS;
        let gap = (summary.mean - want) / summary.mean_error();
        eprintln!(
            "m11_04: drift {d}, {days} days: mean {:+.5} against {want:+.5} ({gap:+.2} SE)",
            summary.mean
        );
        assert!(gap.abs() <= 4.0);
    }

    // L2 proper drifts at its history's shrunk mean.
    let shrunk = history.shrunk_drift(0.04, 21);
    let l2 = HistoricalModel::from_history(&history, 100.0, 0.04, 21).unwrap();
    let summary = Summary::of(l2.terminal_log_returns(3, PATHS).into_iter());
    let want = shrunk.drift * 21.0 / TRADING_DAYS;
    assert!(((summary.mean - want) / summary.mean_error()).abs() <= 4.0);
}

#[test]
fn m11_04_the_drift_is_the_historys_own_mean_shrunk_by_how_sure_it_is() {
    // The figures hang together.
    let (returns, history) = long_history();
    let shrunk = history.shrunk_drift(0.04, 21);
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    assert!((shrunk.sample - mean * TRADING_DAYS).abs() < 1e-12);
    let variance = history.forecast_variances(21).iter().sum::<f64>() / 21.0 * TRADING_DAYS;
    assert!((shrunk.neutral - (0.04 - 0.5 * variance)).abs() < 1e-12);
    let spread = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let t = (shrunk.sample - shrunk.neutral) / ((spread / n).sqrt() * TRADING_DAYS);
    assert!((shrunk.t - t).abs() < 1e-9);
    let weight = t * t / (t * t + DRIFT_HALF_T * DRIFT_HALF_T);
    assert!((shrunk.weight - weight).abs() < 1e-12);
    assert!(
        (shrunk.drift - (shrunk.neutral + weight * (shrunk.sample - shrunk.neutral))).abs() < 1e-12
    );

    // A mean exactly two standard errors from neutral gets half the weight.
    // Shifting every return moves the sample mean and nothing else.
    let shifted = |by: f64| {
        let moved: Vec<f64> = returns.iter().map(|r| r + by / TRADING_DAYS).collect();
        FilteredHistory::from_returns(&moved)
            .unwrap()
            .shrunk_drift(0.04, 21)
    };
    let error = (spread / n).sqrt() * TRADING_DAYS;
    let two = shifted(shrunk.neutral - shrunk.sample + 2.0 * error);
    assert!((two.t - 2.0).abs() < 0.05, "{two:?}");
    assert!((two.weight - 0.5).abs() < 0.02, "{two:?}");

    // An ordinary stock: 16% vol (a 1% day), eight years, a true drift of
    // 2% a year. Its mean is not measurable, and little of it is taken.
    let stock: Vec<f64> = synthetic_returns(2_000, 77)
        .iter()
        .map(|r| r + 0.02 / TRADING_DAYS)
        .collect();
    let ordinary = FilteredHistory::from_returns(&stock)
        .unwrap()
        .shrunk_drift(0.04, 21);
    assert!(ordinary.t.abs() < 2.0, "{ordinary:?}");
    assert!(ordinary.weight < 0.5, "{ordinary:?}");
    assert!(
        (ordinary.drift - ordinary.neutral).abs() < 0.06,
        "{ordinary:?}"
    );

    // A volatility ETP: four times the vol, decaying at 150% a year in log
    // terms. That is many standard errors from neutral, and most of it is
    // taken.
    let etp: Vec<f64> = synthetic_returns(2_000, 77)
        .iter()
        .map(|r| 4.0 * r - 1.5 / TRADING_DAYS)
        .collect();
    let decaying = FilteredHistory::from_returns(&etp)
        .unwrap()
        .shrunk_drift(0.04, 21);
    assert!(decaying.t < -3.0, "{decaying:?}");
    assert!(decaying.weight > 0.7, "{decaying:?}");
    assert!(decaying.drift < -0.8, "{decaying:?}");
    // Never past the sample: shrinkage only pulls towards neutral.
    assert!(decaying.drift > decaying.sample && decaying.drift < decaying.neutral);
}

// Build: the range-based proxy.

fn day(index: usize) -> NaiveDate {
    NaiveDate::from_ymd_opt(2015, 1, 1).unwrap() + TimeDelta::days(index as i64)
}

fn price(value: f64) -> Price {
    Price::new(Decimal::try_from(value).unwrap().round_dp(6)).unwrap()
}

/// Bars whose days are walked in 26 steps at the process's variance, so
/// each has a true range; with `flat`, only its close.
fn bars(days: usize, seed: u64, flat: bool) -> (DailyBars, Vec<f64>) {
    let mut normals = Normals::new(seed, 0);
    let mut rv = vec![1e-4; MONTH];
    let mut close = 100.0_f64;
    let mut out = vec![
        Bar::new(
            day(0),
            price(close),
            price(close),
            price(close),
            price(close),
            Decimal::ONE,
        )
        .unwrap(),
    ];
    let mut variances = Vec::new();
    for index in 1..=days {
        let variance = PROCESS.next(&rv);
        variances.push(variance);
        let step = (variance / 26.0).sqrt();
        let open = close;
        let (mut high, mut low) = (open, open);
        for _ in 0..26 {
            close *= (step * normals.next_normal()).exp();
            high = high.max(close);
            low = low.min(close);
        }
        let r = (close / open).ln();
        rv.push(r * r);
        let (o, h, l, c) = if flat {
            (close, close, close, close)
        } else {
            (open, high, low, close)
        };
        out.push(
            Bar::new(
                day(index),
                price(o),
                price(h),
                price(l),
                price(c),
                Decimal::ONE,
            )
            .unwrap(),
        );
    }
    (DailyBars::new(symbol("TEST"), out).unwrap(), variances)
}

#[test]
fn m11_04_bars_are_filtered_on_a_range_based_variance() {
    let (ranged, variances) = bars(3_000, 9, false);
    let returns: Vec<f64> = ranged.log_returns().into_iter().map(|(_, r)| r).collect();
    let history = FilteredHistory::from_bars(&ranged).unwrap();
    let proxies = history.proxies();
    assert_eq!(proxies.len(), returns.len());

    // On the squared returns' scale: the two sum to the same.
    let squared: f64 = returns.iter().map(|r| r * r).sum();
    let total: f64 = proxies.iter().sum();
    assert!((total / squared - 1.0).abs() < 1e-12, "{total} {squared}");

    // And far less noisy about the day's true variance than they are.
    let noise = |proxy: &[f64]| {
        proxy
            .iter()
            .zip(&variances)
            .map(|(p, v)| (p / v - 1.0).powi(2))
            .sum::<f64>()
            / proxy.len() as f64
    };
    let of_squares = noise(&returns.iter().map(|r| r * r).collect::<Vec<_>>());
    let of_ranges = noise(proxies);
    eprintln!("m11_04: proxy noise {of_ranges:.3} by range, {of_squares:.3} by squared return");
    assert!(of_ranges < of_squares / 3.0);

    // Bars with nothing but a close fall back to the squared returns,
    // exactly.
    let (flat, _) = bars(3_000, 9, true);
    let returns: Vec<f64> = flat.log_returns().into_iter().map(|(_, r)| r).collect();
    let from_bars = FilteredHistory::from_bars(&flat).unwrap();
    assert_eq!(from_bars, FilteredHistory::from_returns(&returns).unwrap());
}

// Check 6

#[test]
fn m11_04_fewer_than_250_returns_is_too_short_and_not_a_fit() {
    assert_eq!((MIN_RETURNS, HISTORY_TOO_SHORT), (250, "history_too_short"));
    let returns = synthetic_returns(400, 1);
    assert_eq!(
        FilteredHistory::from_returns(&returns[..249]),
        Err(HistoricalError::HistoryTooShort {
            need: 250,
            got: 249
        })
    );
    assert!(FilteredHistory::from_returns(&returns[..250]).is_ok());

    // From bars: 250 bars are 249 returns.
    let (short, _) = bars(249, 3, false);
    assert_eq!(
        FilteredHistory::from_bars(&short),
        Err(HistoricalError::HistoryTooShort {
            need: 250,
            got: 249
        })
    );
    let (enough, _) = bars(250, 3, false);
    assert!(FilteredHistory::from_bars(&enough).is_ok());
}
