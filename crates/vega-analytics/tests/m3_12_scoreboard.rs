//! Plan unit M3-12: the scoreboard. Check numbers refer to docs/PLAN.md.

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::historical::{FilteredHistory, HistoricalModel};
use vega_analytics::scoring::{
    crps_empirical, crps_from_draws, origins, score, score_model, uniform_ks_p_value,
};
use vega_quant::har::{Har, MONTH};
use vega_quant::normal;
use vega_quant::paths::Normals;

/// N(0, 1) as a forecast: the scores do not care that a price cannot be
/// negative.
struct StandardNormal;

impl TerminalDistribution for StandardNormal {
    fn pdf(&self, x: f64) -> f64 {
        normal::pdf(x)
    }
    fn cdf(&self, x: f64) -> f64 {
        normal::cdf(x)
    }
    fn sf(&self, x: f64) -> f64 {
        normal::cdf(-x)
    }
    fn quantile(&self, p: f64) -> f64 {
        normal::inv_cdf(p)
    }
    fn mean(&self) -> f64 {
        0.0
    }
    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        let mut normals = Normals::new(seed, 0);
        (0..n).map(|_| normals.next_normal()).collect()
    }
}

// Check 1

#[test]
fn m3_12_crps_of_the_standard_normal() {
    let y = 0.5;
    let crps = StandardNormal.crps(y);
    // σ[z(2Φ(z) − 1) + 2φ(z) − 1/√π], Gneiting and Raftery.
    let closed =
        y * (2.0 * normal::cdf(y) - 1.0) + 2.0 * normal::pdf(y) - 1.0 / std::f64::consts::PI.sqrt();
    eprintln!("m3_12: CRPS by quadrature {crps:.10}, closed form {closed:.10}");
    assert!((crps - 0.331404).abs() <= 1e-6);
    assert!((crps - closed).abs() <= 1e-9);

    let a = StandardNormal.sample(1, 200_000);
    let b = StandardNormal.sample(2, 200_000);
    let estimate = crps_from_draws(&a, &b, y);
    let gap = estimate.errors_from(closed);
    eprintln!(
        "m3_12: CRPS from draws {:.6} ± {:.6} ({gap:+.2} SE)",
        estimate.value, estimate.error
    );
    assert!(gap.abs() <= 4.0);

    // The exact empirical formula agrees with the double sum it replaces.
    let small: Vec<f64> = {
        let mut v = StandardNormal.sample(3, 300);
        v.sort_by(f64::total_cmp);
        v
    };
    let n = small.len() as f64;
    let brute = small.iter().map(|x| (x - y).abs()).sum::<f64>() / n
        - small
            .iter()
            .flat_map(|x| small.iter().map(move |x2| (x - x2).abs()))
            .sum::<f64>()
            / (2.0 * n * n);
    assert!((crps_empirical(&small, y) - brute).abs() <= 1e-12);
}

// Check 2

#[test]
fn m3_12_log_score_of_the_standard_normal() {
    let s = score(&StandardNormal, 0, 0.5);
    assert!((s.log_score - (-1.043939)).abs() <= 1e-6, "{}", s.log_score);
    assert_eq!(s.pit, normal::cdf(0.5));
}

// Check 3

#[test]
fn m3_12_pit_of_draws_from_the_forecast_is_uniform() {
    let years = 30.0 / 365.0;
    let l0 = Lognormal::new(100.0, 0.20, years).unwrap();
    let outcomes = l0.sample(20261129, 2_000);
    let pits: Vec<f64> = outcomes.iter().map(|y| l0.cdf(*y)).collect();
    let p = uniform_ks_p_value(&pits);
    eprintln!("m3_12: L0 PIT KS p-value {p:.3}");
    assert!(p > 0.01);

    // L2 too: its cdf is its own sample's, scored on fresh draws.
    let l2 = l2_model().distribution(5, 20_000).unwrap();
    let pits: Vec<f64> = l2.sample(6, 2_000).iter().map(|y| l2.cdf(*y)).collect();
    let p = uniform_ks_p_value(&pits);
    eprintln!("m3_12: L2 PIT KS p-value {p:.3}");
    assert!(p > 0.01);

    // A forecast too narrow for the outcomes fails the same test.
    let narrow = Lognormal::new(100.0, 0.10, years).unwrap();
    let pits: Vec<f64> = outcomes.iter().map(|y| narrow.cdf(*y)).collect();
    assert!(uniform_ks_p_value(&pits) < 1e-6);
}

/// L2 over 21 days from 2,000 synthetic days of HAR returns.
fn l2_model() -> HistoricalModel {
    let process = Har {
        intercept: 1e-5,
        daily: 0.35,
        weekly: 0.30,
        monthly: 0.25,
    };
    let mut normals = Normals::new(11, 0);
    let mut rv = vec![1e-4; MONTH];
    let mut returns = Vec::new();
    while returns.len() < 2_500 {
        let r = process.next(&rv).sqrt() * normals.next_normal();
        rv.push(r * r);
        returns.push(r);
    }
    let history = FilteredHistory::from_returns(&returns[500..]).unwrap();
    HistoricalModel::from_history(&history, 100.0, 0.0, 21).unwrap()
}

// Check 4

#[test]
fn m3_12_origins_do_not_overlap() {
    assert_eq!(origins(100, 21), [0, 21, 42, 63]);
    assert_eq!(origins(85, 21), [0, 21, 42, 63]);
    assert_eq!(origins(84, 21), [0, 21, 42]);
    assert_eq!(origins(10, 21), Vec::<usize>::new());
    assert_eq!(origins(10, 0), Vec::<usize>::new());
    assert_eq!(origins(5, 1), [0, 1, 2, 3]);
}

// Check 5

#[test]
fn m3_12_doubled_variance_scores_worse_on_both_rules() {
    // 20,000 days of GBM at σ 0.30, scored every 21 days.
    let (vol, horizon) = (0.30_f64, 21usize);
    let dt: f64 = 1.0 / 365.0;
    let mut normals = Normals::new(20261129, 0);
    let mut prices = vec![100.0];
    for _ in 1..20_000 {
        let last = *prices.last().unwrap();
        let z = normals.next_normal();
        prices.push(last * ((-0.5 * vol * vol) * dt + vol * dt.sqrt() * z).exp());
    }
    let years = horizon as f64 * dt;
    let model = |scale: f64| {
        let prices = &prices;
        move |t: usize| -> Option<Box<dyn TerminalDistribution>> {
            Some(Box::new(
                Lognormal::new(prices[t], vol * scale, years).ok()?,
            ))
        }
    };
    let truth = score_model("true", &prices, horizon, model(1.0));
    let wide = score_model("doubled variance", &prices, horizon, model(2.0_f64.sqrt()));
    assert_eq!(truth.scores.len(), origins(prices.len(), horizon).len());
    let (crps_true, crps_wide) = (truth.crps(), wide.crps());
    let (log_true, log_wide) = (truth.log_score(), wide.log_score());
    eprintln!(
        "m3_12: {} origins; CRPS {:.4} against {:.4}; log score {:.4} against {:.4}",
        truth.scores.len(),
        crps_true.value,
        crps_wide.value,
        log_true.value,
        log_wide.value
    );
    assert!(crps_wide.value > crps_true.value);
    assert!(log_wide.value < log_true.value);
    // The PIT histogram shows why: too wide piles PIT values in the middle.
    let middle = |h: &[usize]| h[1] + h[2];
    assert!(middle(&wide.pit_histogram(4)) > middle(&truth.pit_histogram(4)));
}
