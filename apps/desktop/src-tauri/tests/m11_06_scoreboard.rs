//! Plan unit M11-06, the shell's side: the scoreboard's rows on shared
//! origins, with each model's calibration and the origins it could not be
//! fitted at. Check numbers refer to docs/PLAN.md. The ranking, the
//! statistics and the gate (check 2) are `crates/vega-analytics/tests/
//! m11_06_shared_origins.rs`; the table on screen is
//! `apps/desktop/ui/tests/scoreboard.test.tsx`.

use std::sync::Arc;

use vega_analytics::historical::FilteredHistory;
use vega_analytics::scoring::{origins, uniform_ks_statistic};
use vega_desktop::dto::{DistributionKey, ScoreRowView, ScoreboardView};
use vega_desktop::fixtures::Fixtures;
use vega_desktop::history::{self, LiveHistory, PriceHistory, SCORE_HORIZON, WARM_UP};
use vega_domain::{NaiveDate, Stat, TimeDelta};
use vega_quant::paths::{PathSpec, draws};

/// F3's fixture board, as an analysis carries it.
fn uvxy_board() -> (Arc<Vec<history::ScoreRow>>, ScoreboardView) {
    let fixtures = Fixtures::load();
    let fixture = fixtures.get("uvxy").expect("the UVXY fixture");
    let rows = history::scoreboard(fixture);
    let view = ScoreboardView::of(&rows, SCORE_HORIZON, "synthetic history");
    (rows, view)
}

fn row(board: &ScoreboardView, key: DistributionKey) -> &ScoreRowView {
    board
        .rows
        .iter()
        .find(|r| r.key == key)
        .unwrap_or_else(|| panic!("no {key:?} row"))
}

// Check 1

#[test]
fn m11_06_l0_and_l1_are_one_model_over_different_periods_and_tie() {
    let (rows, board) = uvxy_board();
    let (l0, l1) = (
        row(&board, DistributionKey::L0),
        row(&board, DistributionKey::L1),
    );
    // On a fixture L1 is L0's lognormal, scored only from 2024.
    assert!(l1.origins < l0.origins, "{} and {}", l1.origins, l0.origins);
    assert_eq!(l1.scored_from.as_deref().map(|d| &d[..4]), Some("2024"));

    // Equal scores, and a tie.
    assert_eq!(l0.crps, l1.crps);
    assert_eq!(l0.crps_error, l1.crps_error);
    assert_eq!(l0.log_score, l1.log_score);
    assert_eq!(l0.rank, l1.rank);
    assert!(l0.tied && l1.tied);

    // Over their own origins the two read as different models: that is
    // what the board showed before.
    let own = |key: history::ScoreRow| key.record.crps().value;
    let own_of = |name: &str| own(rows.iter().find(|r| r.record.name == name).unwrap().clone());
    eprintln!(
        "m11_06: own origins: L0 {:.4} over {}, L1 {:.4} over {}; shared: {:.4} over {}",
        own_of("L0"),
        l0.origins,
        own_of("L1"),
        l1.origins,
        l0.crps,
        board.common_origins
    );
    assert!((own_of("L0") - own_of("L1")).abs() > 1e-4);

    // Every row's score is over the origins all of them have, and each row
    // states the origins it shares with the best row.
    assert_eq!(board.common_origins, l1.origins);
    let best = &board.rows[0];
    assert_eq!(best.rank, 1);
    assert_eq!(best.shared_origins, best.origins);
    for r in &board.rows {
        assert_eq!(r.shared_origins, r.origins.min(best.origins), "{:?}", r.key);
        assert!(r.shared_origins >= board.common_origins);
    }
    // Best first, ties sharing a rank and the next rank skipping: a row's
    // rank is the one before it where they tie, and its place otherwise.
    // Five rows since M11-09 added L3 and L4.
    let ranks: Vec<u32> = board.rows.iter().map(|r| r.rank).collect();
    assert_eq!(ranks.len(), 5);
    for (place, pair) in board.rows.windows(2).enumerate() {
        let tie = pair[0].crps == pair[1].crps;
        let want = if tie { pair[0].rank } else { place as u32 + 2 };
        assert_eq!(pair[1].rank, want, "{ranks:?}");
    }
    assert!(board.rows.windows(2).all(|w| w[0].crps <= w[1].crps));
}

// Check 3

#[test]
fn m11_06_each_row_carries_its_pit_tenths_and_ks_statistic() {
    let (rows, board) = uvxy_board();
    assert_eq!(board.rows.len(), 5);
    for (scored, shown) in rows.iter().zip(&board.rows) {
        assert_eq!(scored.record.name, format!("{:?}", shown.key));
        // Tenths, over all the model's own origins.
        assert_eq!(shown.pit_tenths.len(), 10);
        assert_eq!(shown.pit_tenths.iter().sum::<u32>(), shown.origins);
        let pits = scored.record.pits();
        for (tenth, count) in shown.pit_tenths.iter().enumerate() {
            let lo = tenth as f64 / 10.0;
            let inside = pits
                .iter()
                .filter(|p| {
                    let bin = ((**p * 10.0) as usize).min(9);
                    bin == tenth
                })
                .count();
            assert_eq!(*count as usize, inside, "{:?} from {lo}", shown.key);
        }
        assert_eq!(shown.ks, uniform_ks_statistic(&pits));
        assert!(
            shown.ks > 0.0 && shown.ks < 0.5,
            "{:?}: {}",
            shown.key,
            shown.ks
        );
        eprintln!(
            "m11_06: {:?}: PIT tenths {:?}, KS {:.4} over {}",
            shown.key, shown.pit_tenths, shown.ks, shown.origins
        );
    }
    // The DTO survives the wire with them.
    let json = serde_json::to_string(&board).unwrap();
    assert!(json.contains("\"pitTenths\":[") && json.contains("\"ks\":"));
    assert!(json.contains("\"commonOrigins\":") && json.contains("\"sharedOrigins\":"));
    assert_eq!(
        serde_json::from_str::<ScoreboardView>(&json).unwrap(),
        board
    );
}

// Check 4

/// `days` seeded daily returns at 60% vol, some days eight times larger.
fn spiky_returns(seed: u64, days: usize) -> Vec<f64> {
    let z = draws(
        &PathSpec {
            paths: 1,
            steps: days,
            years: days as f64 / 252.0,
            seed,
            antithetic: false,
        },
        0,
    );
    z.iter()
        .enumerate()
        .map(|(k, z)| {
            let spike = if k % 97 == 13 { 8.0 } else { 1.0 };
            0.60 / 252.0_f64.sqrt() * z * spike
        })
        .collect()
}

/// The scored origins at which L2 cannot be fitted on `returns`.
fn unfittable(returns: &[f64]) -> Vec<usize> {
    origins(returns.len() + 1, SCORE_HORIZON)
        .into_iter()
        .filter(|t| *t >= WARM_UP && FilteredHistory::from_returns(&returns[..*t]).is_err())
        .collect()
}

/// A live history, the first by seed that filters as a whole and has some
/// origin L2 cannot be fitted at, but not most of them. Since M11-04's
/// guarded fit a spike no longer breaks one, so this is a listing whose
/// price did not move for its first [`STILL`] days: there is no variance
/// to fit until it does.
fn patchy_history() -> (PriceHistory, Vec<usize>) {
    const DAYS: usize = 1_200;
    const STILL: usize = 340;
    (0..400)
        .find_map(|seed| {
            let mut returns = spiky_returns(seed, DAYS);
            returns[..STILL].fill(0.0);
            let filtered = FilteredHistory::from_returns(&returns).ok()?;
            let failed = unfittable(&returns);
            let due = origins(DAYS + 1, SCORE_HORIZON)
                .into_iter()
                .filter(|t| *t >= WARM_UP)
                .count();
            if failed.is_empty() || 2 * failed.len() > due {
                return None;
            }
            let mut closes = vec![20.0];
            for r in &returns {
                closes.push(closes[closes.len() - 1] * r.exp());
            }
            let first: NaiveDate = "2022-01-03".parse().unwrap();
            let dates = (0..=DAYS as i64)
                .map(|k| first + TimeDelta::days(k))
                .collect();
            Some((
                PriceHistory {
                    dates,
                    closes,
                    returns,
                    filtered: Arc::new(filtered),
                },
                failed,
            ))
        })
        .expect("some seeded history has an origin L2 cannot be fitted at")
}

#[test]
fn m11_06_origins_where_l2_could_not_be_fitted_are_counted_on_its_row() {
    let (prices, failed) = patchy_history();
    let due = origins(prices.closes.len(), SCORE_HORIZON)
        .into_iter()
        .filter(|t| *t >= WARM_UP)
        .count();
    let day = *prices.dates.last().unwrap() + TimeDelta::days(1);
    let held = LiveHistory::new(day, Stat::Value(Arc::new(prices)));
    let rows = held.scoreboard(0.60, 0.04).expect("a live scoreboard");
    let board = ScoreboardView::of(&rows, SCORE_HORIZON, "a seeded history");
    let (l0, l2) = (
        row(&board, DistributionKey::L0),
        row(&board, DistributionKey::L2),
    );
    eprintln!(
        "m11_06: {} origins due, L2 not fitted at {}: {failed:?}",
        due,
        failed.len()
    );

    // Counted, and shown on the row; the lognormal is fitted everywhere.
    assert_eq!(l2.unfitted as usize, failed.len());
    assert!(l2.unfitted > 0);
    assert_eq!(l0.unfitted, 0);
    assert_eq!(l0.origins as usize, due);
    assert_eq!((l2.origins + l2.unfitted) as usize, due);

    // And they are in no one's score: both rows are over L2's origins.
    assert_eq!(board.common_origins, l2.origins);
    let scored = rows.iter().find(|r| r.record.name == "L0").unwrap();
    let l2_scored = rows.iter().find(|r| r.record.name == "L2").unwrap();
    let shared: Vec<f64> = scored
        .record
        .scores
        .iter()
        .filter(|s| l2_scored.record.at(s.origin).is_some())
        .map(|s| s.crps)
        .collect();
    assert_eq!(shared.len(), l2.origins as usize);
    let mean = shared.iter().sum::<f64>() / shared.len() as f64;
    assert!((l0.crps - mean).abs() <= 1e-12, "{} vs {mean}", l0.crps);
    assert!((l0.crps - scored.record.crps().value).abs() > 1e-9);
    for failed_at in &failed {
        assert!(l2_scored.record.at(*failed_at).is_none());
        assert!(l2_scored.record.unfitted.contains(failed_at));
    }
    // PIT tenths are over the origins the model was scored on.
    assert_eq!(l2.pit_tenths.iter().sum::<u32>(), l2.origins);
}
