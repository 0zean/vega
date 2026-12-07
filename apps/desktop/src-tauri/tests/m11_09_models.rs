//! Plan unit M11-09, the shell's side: L3 and L4 in the analysis a screen
//! is sent, the default model the scoreboard's gate gives an underlying,
//! and both on the board. Check numbers refer to docs/PLAN.md. The engine's
//! side of checks 1 and 2 is `crates/vega-app/tests/m11_09_models.rs`; the
//! screen's is `apps/desktop/ui/tests/models.test.tsx`.

use std::sync::Arc;

use vega_analytics::calibrated::Gate;
use vega_analytics::scoring::{ModelRecord, Score};
use vega_app::analysis::{Distribution, NO_HISTORY, NOT_VOLATILITY_ETP};
use vega_desktop::codegen::{
    LIVE_F4_LEGS, chain_request, fixture_request, fixture_shell, live_request, live_shell,
};
use vega_desktop::commands;
use vega_desktop::dto::{
    AnalysisView, AnalyzeRequest, DistributionKey, IpcError, ScoreRowView, ScoreboardView,
};
use vega_desktop::fixtures::Fixtures;
use vega_desktop::history::{self, SCORE_HORIZON};
use vega_desktop::payload;
use vega_domain::{Symbol, TimeDelta, market_date};
use vega_testkit::bars::{FixedHistory, as_traded};

const KEYS: [DistributionKey; 5] = [
    DistributionKey::L0,
    DistributionKey::L1,
    DistributionKey::L2,
    DistributionKey::L3,
    DistributionKey::L4,
];

fn under(mut request: AnalyzeRequest, distribution: DistributionKey) -> AnalyzeRequest {
    request.model.distribution = distribution;
    request
}

async fn fixture_analysis(request: &AnalyzeRequest) -> Result<AnalysisView, IpcError> {
    let bytes = commands::analyze(&fixture_shell(), request).await?;
    Ok(payload::decode_message::<AnalysisView>(&bytes).unwrap().0)
}

fn f1() -> AnalyzeRequest {
    fixture_request("test", "iron_condor")
}

fn f4() -> AnalyzeRequest {
    fixture_request("uvxy", "calendar_back_ratio")
}

fn row(board: &ScoreboardView, key: DistributionKey) -> Option<&ScoreRowView> {
    board.rows.iter().find(|r| r.key == key)
}

// Checks 1 and 2

#[tokio::test]
async fn m11_09_a_fixture_analysis_lists_five_models_and_l4_only_for_the_volatility_etp() {
    // UVXY is marked: every model has a value.
    let uvxy = fixture_analysis(&f4()).await.unwrap();
    let keys: Vec<DistributionKey> = uvxy.comparison.iter().map(|m| m.key).collect();
    assert_eq!(keys, KEYS);
    assert!(uvxy.comparison.iter().all(|m| m.pop.is_some()));
    let labels: Vec<&str> = uvxy.comparison.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(labels[3..], ["L3 calibrated", "L4 volatility ETP"]);
    // Each can be chosen: the headline is then that model's.
    for (index, key) in [(3, DistributionKey::L3), (4, DistributionKey::L4)] {
        let chosen = fixture_analysis(&under(f4(), key)).await.unwrap();
        assert_eq!(chosen.assumptions.distribution, labels[index]);
        assert_eq!(Some(chosen.pop), uvxy.comparison[index].pop);
        assert_ne!(chosen.percentiles, uvxy.percentiles);
    }

    // TEST is not: L4 says why, and asking for it is refused.
    let test = fixture_analysis(&f1()).await.unwrap();
    let keys: Vec<DistributionKey> = test.comparison.iter().map(|m| m.key).collect();
    assert_eq!(keys, KEYS);
    assert!(test.comparison[..4].iter().all(|m| m.pop.is_some()));
    assert_eq!(test.comparison[4].pop, None);
    assert_eq!(
        test.comparison[4].reason.as_deref(),
        Some(NOT_VOLATILITY_ETP)
    );
    let refused = fixture_analysis(&under(f1(), DistributionKey::L4)).await;
    let Err(IpcError::Invalid { message }) = refused else {
        panic!("L4 on TEST is refused");
    };
    assert!(message.contains("not marked"), "{message}");
    assert!(
        fixture_analysis(&under(f1(), DistributionKey::L3))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn m11_09_a_live_volatility_etp_has_l4_from_its_own_closes() {
    let uvxy = Symbol::parse("UVXY").unwrap();
    let chain_day = market_date(vega_desktop::codegen::fixture_chain_listing().as_of);
    let analysis = |bars: Option<usize>| {
        let uvxy = uvxy.clone();
        async move {
            let shell = live_shell();
            let source = match bars {
                Some(days) => FixedHistory::new(
                    as_traded(&uvxy, chain_day - TimeDelta::days(1), days, 23.0, &[]),
                    Vec::new(),
                ),
                None => FixedHistory::default(),
            };
            assert!(shell.attach_history(Arc::new(source)));
            commands::load_chain(&shell, &chain_request())
                .await
                .unwrap();
            let bytes = commands::analyze(&shell, &live_request(LIVE_F4_LEGS))
                .await
                .unwrap();
            payload::decode_message::<AnalysisView>(&bytes).unwrap().0
        }
    };

    let with = analysis(Some(700)).await;
    let keys: Vec<DistributionKey> = with.comparison.iter().map(|m| m.key).collect();
    assert_eq!(keys, KEYS);
    assert!(with.comparison.iter().all(|m| m.pop.is_some()), "{with:?}");
    // Its board has L4 and, with no past surfaces to score, no L3: so no
    // gate, and L0 is the default.
    let board = with.scoreboard.as_ref().expect("a live scoreboard");
    assert!(row(board, DistributionKey::L4).is_some());
    assert!(row(board, DistributionKey::L3).is_none());
    assert!(row(board, DistributionKey::L1).is_none());
    assert_eq!(board.gate, None);
    assert_eq!(with.default_distribution, DistributionKey::L0);

    // A marked underlying with no bars: L4 has the history's reason, not
    // "not a volatility ETP".
    let without = analysis(None).await;
    for index in [2, 3, 4] {
        assert_eq!(without.comparison[index].pop, None);
        assert_eq!(
            without.comparison[index].reason.as_deref(),
            Some(NO_HISTORY)
        );
    }
}

// Check 3

/// A record with CRPS `crps[k]` at origin 21·k.
fn record(name: &str, crps: &[f64]) -> ModelRecord {
    ModelRecord {
        name: name.to_string(),
        scores: crps
            .iter()
            .enumerate()
            .map(|(k, value)| Score {
                origin: 21 * k,
                outcome: 1.0,
                crps: *value,
                log_score: 0.0,
                pit: (k as f64 + 0.5) / crps.len() as f64,
            })
            .collect(),
        unfitted: Vec::new(),
    }
}

#[test]
fn m11_09_l3_is_the_default_only_when_the_gate_says_so_and_l0_otherwise() {
    let gate = Gate::default();
    assert_eq!((gate.min_origins, gate.critical), (12, 1.645));
    // L0 scores 0.030 at every origin; L3 by case.
    let l0 = |origins: usize| vec![0.030; origins];
    let steadily_better = |origins: usize| -> Vec<f64> {
        (0..origins)
            .map(|k| 0.030 - 0.002 - 0.0002 * (k % 3) as f64)
            .collect()
    };
    let better_by_luck: Vec<f64> = (0..12)
        .map(|k| {
            if k == 0 {
                0.030 - 0.020
            } else {
                0.030 + 0.0005
            }
        })
        .collect();
    let worse: Vec<f64> = (0..12).map(|k| 0.031 + 0.0002 * (k % 3) as f64).collect();
    let cases: [(&str, usize, Vec<f64>, Distribution); 4] = [
        (
            "better at every origin, 12 of them",
            12,
            steadily_better(12),
            Distribution::L3,
        ),
        (
            "as much better, over 11",
            11,
            steadily_better(11),
            Distribution::L0,
        ),
        (
            "better on average by one lucky origin",
            12,
            better_by_luck,
            Distribution::L0,
        ),
        ("worse", 12, worse, Distribution::L0),
    ];
    for (case, origins, l3, want) in cases {
        let rows = history::board_of(vec![
            (Distribution::L0, record("L0", &l0(origins))),
            (Distribution::L2, record("L2", &l0(origins))),
            (Distribution::L3, record("L3", &l3)),
        ]);
        let decision = history::gate(&rows).expect("a board with L0 and L3");
        assert_eq!(decision.origins, origins, "{case}");
        assert_eq!(history::default_distribution(&rows), want, "{case}");
        // The screen is told the same, and on what.
        let shown = ScoreboardView::of(&rows, SCORE_HORIZON, "a table")
            .gate
            .expect("a gate");
        assert_eq!(shown.l3_is_default, want == Distribution::L3, "{case}");
        assert_eq!(shown.origins as usize, origins);
        assert_eq!((shown.min_origins, shown.critical), (12, 1.645));
        let mean_better = l3.iter().sum::<f64>() < 0.030 * origins as f64;
        assert_eq!(
            shown.statistic.is_some_and(|s| s > 0.0),
            mean_better,
            "{case}"
        );
    }
    // A board with no L3 has no gate, and L0.
    let rows = history::board_of(vec![
        (Distribution::L0, record("L0", &l0(12))),
        (Distribution::L2, record("L2", &steadily_better(12))),
    ]);
    assert!(history::gate(&rows).is_none());
    assert_eq!(history::default_distribution(&rows), Distribution::L0);
    assert_eq!(
        ScoreboardView::of(&rows, SCORE_HORIZON, "a table").gate,
        None
    );
}

#[tokio::test]
async fn m11_09_each_fixtures_analysis_carries_the_default_its_board_earned() {
    let fixtures = Fixtures::load();
    for (id, request) in [("test", f1()), ("uvxy", f4())] {
        let rows = history::scoreboard(fixtures.get(id).unwrap());
        let decision = history::gate(&rows).expect("a fixture board has L3");
        let view = fixture_analysis(&request).await.unwrap();
        let shown = view.scoreboard.as_ref().unwrap().gate.as_ref().unwrap();
        assert_eq!(shown.l3_is_default, decision.candidate_is_default);
        assert_eq!(shown.origins as usize, decision.origins);
        assert_eq!(shown.statistic, decision.statistic);
        let want = if decision.candidate_is_default {
            DistributionKey::L3
        } else {
            DistributionKey::L0
        };
        assert_eq!(view.default_distribution, want);
        eprintln!(
            "m11_09: {id}: L3 against L0 over {} origins, statistic {:?}: default {want:?}",
            decision.origins, decision.statistic
        );
        // On these synthetic histories L3 has not earned it.
        assert_eq!(want, DistributionKey::L0);
        assert!(decision.origins >= Gate::default().min_origins);
        // The request is not changed by the default: it is the screen's to
        // apply.
        assert_eq!(view.assumptions.distribution, "L0 lognormal");
    }
}

// Check 4

#[test]
fn m11_09_l3_and_l4_are_on_the_board_on_the_origins_every_row_shares() {
    let fixtures = Fixtures::load();
    let rows = history::scoreboard(fixtures.get("uvxy").unwrap());
    let board = ScoreboardView::of(&rows, SCORE_HORIZON, "synthetic history");
    let shown = |key| row(&board, key).unwrap_or_else(|| panic!("no {key:?} row"));
    let (l0, l1, l2, l3, l4) = (
        shown(DistributionKey::L0),
        shown(DistributionKey::L1),
        shown(DistributionKey::L2),
        shown(DistributionKey::L3),
        shown(DistributionKey::L4),
    );
    assert_eq!(board.rows.len(), 5);

    // L3 is read from option prices: scored from 2024, at L1's origins.
    assert_eq!(l3.scored_from.as_deref().map(|d| &d[..4]), Some("2024"));
    assert_eq!(l3.origins, l1.origins);
    // L4 is fitted to closes: scored wherever L0 and L2 are.
    assert_eq!(l4.scored_from, None);
    assert_eq!(l4.origins + l4.unfitted, l0.origins);
    assert_eq!(l2.origins + l2.unfitted, l0.origins);
    assert!(l4.origins > l3.origins);

    // Every row's score is over the origins all five have: recomputed here
    // from each record.
    let scored = |name: &str| &rows.iter().find(|r| r.record.name == name).unwrap().record;
    let shared: Vec<usize> = scored("L3")
        .scores
        .iter()
        .map(|s| s.origin)
        .filter(|origin| rows.iter().all(|r| r.record.at(*origin).is_some()))
        .collect();
    assert_eq!(board.common_origins as usize, shared.len());
    assert!(shared.len() >= 30, "{}", shared.len());
    for (name, view) in [("L0", l0), ("L1", l1), ("L2", l2), ("L3", l3), ("L4", l4)] {
        let mean = shared
            .iter()
            .map(|origin| scored(name).at(*origin).unwrap().crps)
            .sum::<f64>()
            / shared.len() as f64;
        assert!(
            (view.crps - mean).abs() <= 1e-12,
            "{name}: {} vs {mean}",
            view.crps
        );
        assert!(view.crps > 0.0 && view.log_score.is_finite());
        assert_eq!(view.pit_tenths.iter().sum::<u32>(), view.origins);
    }
    // L3 and L4 are models of their own: no row's score is another's,
    // but for L0 and L1, which a fixture makes the same lognormal.
    let mut scores: Vec<f64> = board.rows.iter().map(|r| r.crps).collect();
    scores.dedup();
    assert_eq!(scores.len(), 4, "{scores:?}");
    // And L3's scores are finite at every origin.
    assert!(
        scored("L3")
            .scores
            .iter()
            .all(|s| s.crps.is_finite() && s.log_score.is_finite())
    );

    // A fixture that is no volatility ETP has L3 and no L4 row.
    let rows = history::scoreboard(fixtures.get("test").unwrap());
    let board = ScoreboardView::of(&rows, SCORE_HORIZON, "synthetic history");
    assert!(row(&board, DistributionKey::L3).is_some());
    assert!(row(&board, DistributionKey::L4).is_none());
    assert_eq!(board.rows.len(), 4);
}
