//! Plan unit M6-05: L3, calibrated and pooled. Check numbers refer to
//! docs/PLAN.md.

use vega_analytics::calibrated::{
    BetaCalibrated, CalibrationError, Gate, Pool, Rescaled, beta_pdf, fit_beta, incomplete_beta,
    inverse_incomplete_beta,
};
use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::scoring::{ModelRecord, Score};

const FORWARD: f64 = 100.0;
const YEARS: f64 = 30.0 / 365.0;

fn l0(vol: f64) -> Lognormal {
    Lognormal::new(FORWARD, vol, YEARS).unwrap()
}

/// Points across the body and both tails of a vol-1.00 month.
fn grid() -> Vec<f64> {
    (1..=60).map(|i| 30.0 + 3.0 * f64::from(i)).collect()
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance * b.abs().max(1.0)
}

// Check 1

#[test]
fn m6_05_rescaling_iv_1_00_to_realised_0_80_multiplies_variance_by_0_64() {
    let rescaled = Rescaled::new(l0(1.00), FORWARD, 1.00, 0.80).unwrap();
    assert!((rescaled.variance_factor() - 0.64).abs() <= 1e-6);

    // The log price's spread, read from its quantiles, shrinks by 0.8:
    // its variance by 0.64.
    let spread = |d: &dyn TerminalDistribution| {
        (d.quantile(0.841_344_746).ln() - d.quantile(0.158_655_254).ln()) / 2.0
    };
    let ratio = (spread(&rescaled) / spread(&l0(1.00))).powi(2);
    assert!((ratio - 0.64).abs() <= 1e-6, "{ratio}");

    // On a lognormal the result is the lognormal at the forecast vol,
    // mean still at the forward.
    let target = l0(0.80);
    for x in grid() {
        assert!(close(rescaled.cdf(x), target.cdf(x), 1e-9), "cdf at {x}");
        assert!(close(rescaled.pdf(x), target.pdf(x), 1e-9), "pdf at {x}");
        assert!(close(rescaled.sf(x), target.sf(x), 1e-9), "sf at {x}");
    }
    assert_eq!(rescaled.mean(), FORWARD);
    let draws = rescaled.sample(7, 20_000);
    let mean = draws.iter().sum::<f64>() / draws.len() as f64;
    let sd = (draws.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / draws.len() as f64).sqrt();
    assert!((mean - FORWARD).abs() <= 4.0 * sd / (draws.len() as f64).sqrt());

    assert_eq!(
        Rescaled::new(l0(1.0), FORWARD, 0.0, 0.8).unwrap_err(),
        CalibrationError::BadVol
    );
}

// Check 2

#[test]
fn m6_05_pool_weights_sum_to_1_and_identical_densities_pool_to_the_input() {
    let (a, b, c) = (l0(1.0), l0(0.6), l0(1.4));
    let table: [&[f64]; 5] = [
        &[1.0, 1.0],
        &[2.0, 3.0],
        &[0.1, 0.7, 0.2],
        &[5.0, 0.0, 1.0],
        &[1e-9, 3e-9, 2e-9],
    ];
    for raw in table {
        let parts: Vec<&dyn TerminalDistribution> = vec![&a, &b, &c];
        let pool = Pool::new(raw.iter().copied().zip(parts).collect()).unwrap();
        let weights = pool.weights();
        let total: f64 = weights.iter().sum();
        assert!((total - 1.0).abs() <= 1e-15, "{raw:?}: {total}");
        let raw_total: f64 = raw.iter().sum();
        for (w, r) in weights.iter().zip(raw) {
            assert!((w - r / raw_total).abs() <= 1e-15, "{raw:?}");
        }
        // The pooled CDF is the weighted one, and its quantile inverts it.
        for x in [60.0, 100.0, 150.0] {
            let expected: f64 = weights
                .iter()
                .zip([&a, &b, &c])
                .map(|(w, d)| w * d.cdf(x))
                .sum();
            assert!(close(pool.cdf(x), expected, 1e-15));
        }
        for p in [0.05, 0.5, 0.95] {
            assert!(
                (pool.cdf(pool.quantile(p)) - p).abs() <= 1e-12,
                "{raw:?} at {p}"
            );
        }
    }

    // Two copies of one density pool to that density.
    let (first, second) = (l0(1.0), l0(1.0));
    for weights in [(1.0, 1.0), (0.3, 0.7), (9.0, 1.0)] {
        let pool = Pool::new(vec![
            (weights.0, &first as &dyn TerminalDistribution),
            (weights.1, &second as &dyn TerminalDistribution),
        ])
        .unwrap();
        for x in grid() {
            assert!(close(pool.pdf(x), first.pdf(x), 1e-14), "pdf at {x}");
            assert!(close(pool.cdf(x), first.cdf(x), 1e-14), "cdf at {x}");
            assert!(close(pool.sf(x), first.sf(x), 1e-14), "sf at {x}");
        }
        for p in [0.001, 0.1587, 0.5, 0.8413, 0.999] {
            assert!(
                close(pool.quantile(p), first.quantile(p), 1e-12),
                "q at {p}"
            );
        }
        assert!(close(pool.mean(), first.mean(), 1e-14));
    }

    let one: &dyn TerminalDistribution = &first;
    assert_eq!(Pool::new(vec![]).err(), Some(CalibrationError::EmptyPool));
    for bad in [
        vec![(-1.0, one), (2.0, one)],
        vec![(0.0, one)],
        vec![(f64::NAN, one)],
    ] {
        assert_eq!(Pool::new(bad).err(), Some(CalibrationError::BadWeights));
    }
}

// Check 3

#[test]
fn m6_05_beta_calibration_with_1_1_is_the_identity() {
    let inner = l0(1.0);
    let identity = BetaCalibrated::new(inner, 1.0, 1.0).unwrap();
    for x in grid() {
        assert!(close(identity.cdf(x), inner.cdf(x), 1e-14), "cdf at {x}");
        assert!(close(identity.sf(x), inner.sf(x), 1e-14), "sf at {x}");
        assert!(close(identity.pdf(x), inner.pdf(x), 1e-14), "pdf at {x}");
    }
    for p in [0.001, 0.1, 0.5, 0.9, 0.999] {
        assert!(
            close(identity.quantile(p), inner.quantile(p), 1e-12),
            "q at {p}"
        );
    }
    assert!(close(identity.mean(), FORWARD, 1e-9), "{}", identity.mean());
    for i in 0..=100 {
        let u = f64::from(i) / 100.0;
        assert!((incomplete_beta(u, 1.0, 1.0) - u).abs() <= 1e-15, "{u}");
        assert_eq!(beta_pdf(u, 1.0, 1.0), 1.0);
    }

    // The same machinery away from (1, 1): Beta(2, 3) at 0.5 is 11/16,
    // Beta(2, 2) at 0.3 is 3·0.09 − 2·0.027.
    assert!((incomplete_beta(0.5, 2.0, 3.0) - 0.6875).abs() <= 1e-15);
    assert!((incomplete_beta(0.3, 2.0, 2.0) - 0.216).abs() <= 1e-15);
    assert!((inverse_incomplete_beta(0.6875, 2.0, 3.0) - 0.5).abs() <= 1e-12);
    let leaning = BetaCalibrated::new(inner, 2.0, 3.0).unwrap();
    let median = inner.quantile(0.5);
    assert!((leaning.cdf(median) - 0.6875).abs() <= 1e-15);

    // PITs spread evenly over [0, 1] fit back to about (1, 1).
    let even: Vec<f64> = (0..1000).map(|i| (f64::from(i) + 0.5) / 1000.0).collect();
    let (a, b) = fit_beta(&even).unwrap();
    assert!(
        (a - 1.0).abs() <= 1e-5 && (b - 1.0).abs() <= 1e-5,
        "{a}, {b}"
    );
    assert_eq!(fit_beta(&[0.5]), None);
    assert_eq!(
        BetaCalibrated::new(inner, 0.0, 1.0).err().map(|_| ()),
        Some(())
    );
}

// Check 4

/// A record scored at origins 0, 21, 42, … with these CRPS values.
fn record(name: &str, crps: &[f64]) -> ModelRecord {
    ModelRecord {
        name: name.to_string(),
        scores: crps
            .iter()
            .enumerate()
            .map(|(i, &crps)| Score {
                origin: 21 * i,
                outcome: FORWARD,
                crps,
                log_score: 0.0,
                pit: 0.5,
            })
            .collect(),
        unfitted: Vec::new(),
    }
}

/// (case, gate, incumbent CRPS per origin, L3 CRPS per origin, L3 default?)
type Case = (&'static str, Gate, Vec<f64>, Vec<f64>, bool);

/// Since M11-06 the gate's rule is Diebold and Mariano's test on the CRPS
/// differences, not a margin on the means; `m11_06_gate.rs` has its table.
/// These are the cases this unit named, under that rule.
#[test]
fn m6_05_l3_becomes_default_only_when_it_beats_the_incumbent_by_the_margin() {
    let gate = Gate::default();
    assert_eq!((gate.critical, gate.min_origins), (1.645, 12));
    let strict = Gate {
        critical: 3.0,
        min_origins: 3,
    };
    // Better by 0.06 on average, with a wobble from origin to origin.
    let wobbling = |n: usize, by: f64, swing: f64| -> Vec<f64> {
        (0..n)
            .map(|i| 1.0 - by + if i.is_multiple_of(2) { swing } else { -swing })
            .collect()
    };
    let table: Vec<Case> = vec![
        (
            "6% better at every origin, over 12",
            gate,
            vec![1.0; 12],
            vec![0.94; 12],
            true,
        ),
        (
            "6% better on average, steadily, over 12",
            gate,
            vec![1.0; 12],
            wobbling(12, 0.06, 0.05),
            true,
        ),
        (
            "6% better on average, but by luck, over 12",
            gate,
            vec![1.0; 12],
            wobbling(12, 0.06, 0.30),
            false,
        ),
        (
            "much better over 11",
            gate,
            vec![1.0; 11],
            vec![0.5; 11],
            false,
        ),
        ("worse over 30", gate, vec![1.0; 30], vec![1.2; 30], false),
        (
            "the same over 30",
            gate,
            vec![1.0; 30],
            vec![1.0; 30],
            false,
        ),
        (
            "better on average, not on each origin",
            gate,
            [vec![1.0; 6], vec![2.0; 6]].concat(),
            [vec![1.2; 6], vec![1.6; 6]].concat(),
            false,
        ),
        (
            "12 origins, but L3 scored on only 11 of them",
            gate,
            vec![1.0; 12],
            vec![0.5; 11],
            false,
        ),
        (
            "steadily better, a stricter gate, over 3",
            strict,
            vec![1.0; 3],
            vec![0.89, 0.90, 0.88],
            true,
        ),
        (
            "better by luck, a stricter gate, over 3",
            strict,
            vec![1.0; 3],
            vec![0.60, 1.10, 0.97],
            false,
        ),
        ("no history", gate, vec![], vec![], false),
    ];
    for (case, gate, incumbent, candidate, expected) in table {
        let decision = gate.decide(&record("L2", &incumbent), &record("L3", &candidate));
        assert_eq!(
            decision.candidate_is_default, expected,
            "{case}: {decision:?}"
        );
        assert_eq!(
            decision.origins,
            incumbent.len().min(candidate.len()),
            "{case}"
        );
    }

    // Only shared origins count: L3's extra origins and L2's missing ones
    // do not.
    let mut l3 = record("L3", &[0.9; 14]);
    l3.scores.retain(|s| s.origin != 42);
    let decision = gate.decide(&record("L2", &[1.0; 12]), &l3);
    assert_eq!(decision.origins, 11);
    assert!(!decision.candidate_is_default);
    assert_eq!(
        decision.candidate_crps.map(|c| (c * 1e9).round()),
        Some(0.9e9)
    );
}
