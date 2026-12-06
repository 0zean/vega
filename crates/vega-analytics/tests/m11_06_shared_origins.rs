//! Plan unit M11-06, the engine's side: the scoreboard on shared origins
//! and the gate as a test. Check numbers refer to docs/PLAN.md. The
//! shell's side, with the DTO, is `apps/desktop/src-tauri/tests/
//! m11_06_scoreboard.rs`.

use vega_analytics::calibrated::Gate;
use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::scoring::{
    Attempt, ModelRecord, Score, board, compare, origins, score_attempts, score_model,
    uniform_ks_statistic,
};
use vega_quant::paths::{PathSpec, draws};

const HORIZON: usize = 21;
const YEARS: f64 = 21.0 / 252.0;

/// Ten years of daily prices: stormy for the first six, calm after.
fn two_regimes() -> Vec<f64> {
    let days = 2_520;
    let z = draws(
        &PathSpec {
            paths: 1,
            steps: days,
            years: 10.0,
            seed: 1106,
            antithetic: false,
        },
        0,
    );
    let mut price = 100.0;
    let mut prices = vec![price];
    for (k, z) in z.iter().enumerate() {
        let vol: f64 = if k < 1_512 { 0.60 } else { 0.15 };
        price *= (vol * (1.0_f64 / 252.0).sqrt() * z).exp();
        prices.push(price);
    }
    prices
}

/// A lognormal at `vol` on today's price, scored from day `from` on.
fn lognormal_from(name: &str, prices: &[f64], vol: f64, from: usize) -> ModelRecord {
    score_model(name, prices, HORIZON, |t| {
        (t >= from).then(|| {
            Box::new(Lognormal::new(prices[t], vol, YEARS).unwrap())
                as Box<dyn TerminalDistribution>
        })
    })
}

/// A record with these CRPS values at origins 0, 21, 42, ….
fn record(name: &str, crps: &[f64]) -> ModelRecord {
    ModelRecord {
        name: name.to_string(),
        scores: crps
            .iter()
            .enumerate()
            .map(|(i, &crps)| Score {
                origin: HORIZON * i,
                outcome: 100.0,
                crps,
                log_score: 0.0,
                pit: 0.5,
            })
            .collect(),
        unfitted: Vec::new(),
    }
}

// Check 1

#[test]
fn m11_06_identical_models_over_different_periods_score_equal_and_tie() {
    let prices = two_regimes();
    // The same model twice: one scored over all ten years, one only over
    // the calm last four, as a model built on option prices would be.
    let long = lognormal_from("all ten years", &prices, 0.30, 0);
    let short = lognormal_from("the last four", &prices, 0.30, 1_512);
    assert_eq!(long.scores.len(), 120);
    assert_eq!(short.scores.len(), 48);

    // On their own origins they look like different models: the long one
    // carries the storms.
    let (own_long, own_short) = (long.crps().value, short.crps().value);
    eprintln!(
        "m11_06: on their own origins: {own_long:.4} over ten years, {own_short:.4} over four"
    );
    assert!(own_long > 2.0 * own_short);

    // On the board they are the same.
    for records in [[&long, &short], [&short, &long]] {
        let board = board(&records);
        assert_eq!(board.common, 48);
        let [first, second] = board.standings[..] else {
            panic!("two standings");
        };
        assert_eq!(first.crps.value, second.crps.value);
        assert_eq!(first.log_score.value, second.log_score.value);
        assert_eq!((first.rank, second.rank), (1, 1));
        assert!(first.tied && second.tied);
        // Ties keep the order given.
        assert_eq!((first.index, second.index), (0, 1));
        // Each states the origins it shares with the best row: the first of
        // the pair stands as best, with all its own; the other shares the
        // four calm years with it.
        assert_eq!(first.shared_with_best, records[0].scores.len());
        assert_eq!(second.shared_with_best, 48);
        assert!((first.crps.value - own_short).abs() <= 1e-12);
    }

    // A third, worse model ranks after the pair, and says how much of its
    // record it shares with the best.
    let wide = lognormal_from("three times the vol", &prices, 0.90, 756);
    let board = board(&[&wide, &long, &short]);
    assert_eq!(board.common, 48);
    let ranks: Vec<(usize, usize, bool)> = board
        .standings
        .iter()
        .map(|s| (s.index, s.rank, s.tied))
        .collect();
    assert_eq!(ranks, [(1, 1, true), (2, 1, true), (0, 3, false)]);
    let last = board.standings[2];
    assert!(last.crps.value > board.standings[0].crps.value);
    // The best row is the ten-year one: the wide model has 84 origins, all
    // of them among its 120.
    assert_eq!(wide.scores.len(), 84);
    assert_eq!(last.shared_with_best, 84);
    assert_eq!(board.standings[1].shared_with_best, 48);
    assert_eq!(board.standings[0].shared_with_best, 120);
}

#[test]
fn m11_06_models_with_no_origin_in_common_are_scored_apart_and_say_so() {
    let early = record("early", &[1.0, 1.2, 1.1]);
    let mut late = record("late", &[0.5, 0.6, 0.7]);
    for s in &mut late.scores {
        s.origin += 1_000;
    }
    let board = board(&[&early, &late]);
    assert_eq!(board.common, 0);
    assert_eq!(board.standings[0].index, 1);
    assert_eq!(board.standings[0].shared_with_best, 3);
    assert_eq!(board.standings[1].shared_with_best, 0);
    assert_eq!(board.standings[1].crps.value, early.crps().value);
    assert!(compare(&early, &late).statistic.is_none());
    assert_eq!(compare(&early, &late).origins, 0);
}

// Check 2

/// CRPS values whose differences from a constant 1.0 have mean `by` and
/// alternate `swing` either side of it: over n origins the statistic is
/// by · √(n − 1) / swing exactly.
fn better_by(n: usize, by: f64, swing: f64) -> Vec<f64> {
    (0..n)
        .map(|i| 1.0 - by + if i.is_multiple_of(2) { swing } else { -swing })
        .collect()
}

/// (case, gate, incumbent CRPS per origin, candidate CRPS per origin, the
/// statistic expected, promoted?)
type Case = (&'static str, Gate, Vec<f64>, Vec<f64>, Option<f64>, bool);

#[test]
fn m11_06_the_gate_promotes_only_past_1_645_over_enough_origins() {
    let gate = Gate::default();
    assert_eq!((gate.critical, gate.min_origins), (1.645, 12));
    let longer = Gate {
        critical: 1.645,
        min_origins: 24,
    };
    let root11 = 11.0_f64.sqrt();
    let table: Vec<Case> = vec![
        (
            "just past the critical value over 12",
            gate,
            vec![1.0; 12],
            better_by(12, 0.05, 0.05 * root11 / 1.66),
            Some(1.66),
            true,
        ),
        (
            "just short of it over 12",
            gate,
            vec![1.0; 12],
            better_by(12, 0.05, 0.05 * root11 / 1.63),
            Some(1.63),
            false,
        ),
        (
            "far past it, but over 10",
            gate,
            vec![1.0; 10],
            better_by(10, 0.30, 0.05),
            Some(0.30 * 9.0_f64.sqrt() / 0.05),
            false,
        ),
        (
            "a big mean improvement that is mostly luck",
            gate,
            vec![1.0; 12],
            better_by(12, 0.20, 0.50),
            Some(0.20 * root11 / 0.50),
            false,
        ),
        (
            "a small improvement at every origin",
            gate,
            vec![1.0; 12],
            better_by(12, 0.01, 0.002),
            Some(0.01 * root11 / 0.002),
            true,
        ),
        (
            "the same improvement at every origin",
            gate,
            vec![1.0; 12],
            vec![0.99; 12],
            Some(f64::INFINITY),
            true,
        ),
        (
            "worse, and reliably",
            gate,
            vec![1.0; 30],
            better_by(30, -0.05, 0.02),
            Some(-0.05 * 29.0_f64.sqrt() / 0.02),
            false,
        ),
        (
            "the same score at every origin",
            gate,
            vec![1.0; 30],
            vec![1.0; 30],
            None,
            false,
        ),
        (
            "past the critical value over 12, where 24 are required",
            longer,
            vec![1.0; 12],
            better_by(12, 0.05, 0.02),
            Some(0.05 * root11 / 0.02),
            false,
        ),
        (
            "past it over 24, where 24 are required",
            longer,
            vec![1.0; 24],
            better_by(24, 0.05, 0.10),
            Some(0.05 * 23.0_f64.sqrt() / 0.10),
            true,
        ),
        ("one shared origin", gate, vec![1.0], vec![0.1], None, false),
        ("no history", gate, vec![], vec![], None, false),
    ];
    for (case, gate, incumbent, candidate, statistic, promoted) in table {
        let decision = gate.decide(&record("L2", &incumbent), &record("L3", &candidate));
        assert_eq!(
            decision.candidate_is_default, promoted,
            "{case}: {decision:?}"
        );
        assert_eq!(
            decision.origins,
            incumbent.len().min(candidate.len()),
            "{case}"
        );
        match (decision.statistic, statistic) {
            (None, None) => {}
            (Some(got), Some(want)) if want.is_infinite() => assert_eq!(got, want, "{case}"),
            (Some(got), Some(want)) => {
                assert!(
                    (got - want).abs() <= 1e-6 * want.abs(),
                    "{case}: {got} vs {want}"
                );
            }
            (got, want) => panic!("{case}: {got:?} vs {want:?}"),
        }
        // The rule itself, read back from the decision.
        let rule = decision.origins >= gate.min_origins
            && decision.statistic.is_some_and(|dm| dm > gate.critical);
        assert_eq!(decision.candidate_is_default, rule, "{case}");
    }
}

#[test]
fn m11_06_the_statistic_is_on_shared_origins_only() {
    // The candidate is scored at two origins the incumbent lacks, and
    // lacks one the incumbent has: 11 are shared.
    let incumbent = record("L2", &[1.0; 12]);
    let mut candidate = record("L3", &better_by(14, 0.05, 0.01));
    candidate.scores.retain(|s| s.origin != 42);
    let compared = compare(&incumbent, &candidate);
    assert_eq!(compared.origins, 11);
    let decision = Gate::default().decide(&incumbent, &candidate);
    assert_eq!(decision.origins, 11);
    assert!(decision.statistic.unwrap() > 1.645);
    assert!(!decision.candidate_is_default);
    // First minus second: swapped, the statistic changes sign.
    let swapped = compare(&candidate, &incumbent);
    assert!((swapped.statistic.unwrap() + compared.statistic.unwrap()).abs() <= 1e-9);
}

// Check 3

#[test]
fn m11_06_pit_tenths_and_the_ks_statistic() {
    // Largest gap of {0.1, 0.4, 0.7} from the diagonal: 1 − 0.7 at the top.
    assert!((uniform_ks_statistic(&[0.4, 0.1, 0.7]) - 0.3).abs() <= 1e-12);
    assert_eq!(uniform_ks_statistic(&[]), 0.0);
    // Evenly spread mid-bin values are as uniform as n values get.
    let even: Vec<f64> = (0..10).map(|i| 0.05 + 0.1 * f64::from(i)).collect();
    assert!((uniform_ks_statistic(&even) - 0.05).abs() <= 1e-12);

    let mut scored = record("m", &[1.0; 6]);
    for (s, pit) in scored
        .scores
        .iter_mut()
        .zip([0.0, 0.05, 0.31, 0.39, 0.999, 1.0])
    {
        s.pit = pit;
    }
    assert_eq!(scored.pit_histogram(10), [2, 0, 0, 2, 0, 0, 0, 0, 0, 2]);
    assert_eq!(
        scored.ks_statistic(),
        uniform_ks_statistic(&[0.0, 0.05, 0.31, 0.39, 0.999, 1.0])
    );
}

// Check 4

#[test]
fn m11_06_origins_where_a_model_could_not_be_fitted_are_counted() {
    let prices = two_regimes();
    let all = origins(prices.len(), HORIZON);
    // Not offered for the first year; unfittable at every fifth origin
    // after it.
    let record = score_attempts("patchy", &prices, HORIZON, |t| {
        if t < 252 {
            Attempt::NotOffered
        } else if (t / HORIZON).is_multiple_of(5) {
            Attempt::Unfitted
        } else {
            Attempt::Forecast(Box::new(Lognormal::new(prices[t], 0.3, YEARS).unwrap()))
        }
    });
    let due: Vec<usize> = all.iter().copied().filter(|t| *t >= 252).collect();
    let failed: Vec<usize> = due
        .iter()
        .copied()
        .filter(|t| (t / HORIZON).is_multiple_of(5))
        .collect();
    assert_eq!(record.unfitted, failed);
    assert!(!failed.is_empty());
    assert_eq!(record.scores.len() + record.unfitted.len(), due.len());
    // No failed origin is scored.
    assert!(failed.iter().all(|t| record.at(*t).is_none()));

    // `score_model` keeps its meaning: a `None` is skipped, not counted.
    let quiet = score_model("quiet", &prices, HORIZON, |_| None);
    assert!(quiet.scores.is_empty() && quiet.unfitted.is_empty());

    // On a board the failed origins are common to no one: a model that
    // was fitted everywhere is scored there on the origins both have.
    let whole = lognormal_from("whole", &prices, 0.3, 252);
    let board = board(&[&whole, &record]);
    assert_eq!(board.common, record.scores.len());
    assert!(board.standings[0].tied && board.standings[1].tied);
}
