//! Plan unit M10-02, the shell's side: a live analysis carries the
//! underlying's own history, fetched once a day through the `History`
//! port and kept in the bar cache. Check numbers refer to docs/PLAN.md.
//! Check 1 and the payloads of check 2 are
//! `crates/vega-alpaca/tests/m10_02_bars.rs`; the adjustment and the
//! reasons themselves are `crates/vega-app/tests/m10_02_history.rs`.

use std::str::FromStr;
use std::sync::Arc;

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::scoring::score_model;
use vega_app::analysis::{HISTORY_TOO_SHORT, NO_HISTORY};
use vega_app::history::{Fetched, history_start, price_history};
use vega_desktop::bars::BarCache;
use vega_desktop::codegen::{
    FixedBroker, LIVE_F4_LEGS, LIVE_LEGS, StoppedClock, chain_request, live_request, live_shell,
};
use vega_desktop::commands::{self, Shell};
use vega_desktop::dto::{
    AnalysisView, AnalyzeRequest, DistributionKey, IpcError, ScoreboardView, StatisticsRequest,
};
use vega_desktop::history::{HISTORY_FAILED, SCORE_HORIZON, WARM_UP};
use vega_desktop::payload;
use vega_desktop::store::{Archive, SCHEMA_VERSION};
use vega_domain::{Decimal, NaiveDate, Split, Symbol, TimeDelta, market_date};
use vega_testkit::bars::{FixedHistory, as_traded};

type LiveShell = Shell<StoppedClock, FixedBroker>;

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

/// The fixture chain's own date: a history holds the days before it.
fn chain_day() -> NaiveDate {
    market_date(vega_desktop::codegen::fixture_chain_listing().as_of)
}

fn yesterday() -> NaiveDate {
    chain_day() - TimeDelta::days(1)
}

/// UVXY's 1-for-10 reverse split, as `fixtures/alpaca/corporate_actions.json`
/// has it.
fn reverse_split() -> Split {
    Split::new(
        uvxy(),
        day("2024-04-11"),
        Decimal::from(10),
        Decimal::from(1),
    )
    .unwrap()
}

/// `days` of UVXY as traded up to the day before the chain's, ending near
/// its spot, across the reverse split.
fn source(days: usize) -> Arc<FixedHistory> {
    let split = reverse_split();
    Arc::new(FixedHistory::new(
        as_traded(
            &uvxy(),
            yesterday(),
            days,
            23.0,
            std::slice::from_ref(&split),
        ),
        vec![split],
    ))
}

/// A live shell with the chain loaded and `history` as its bar source.
async fn shell_with(history: &Arc<FixedHistory>) -> LiveShell {
    let shell = live_shell();
    assert!(shell.attach_history(Arc::clone(history)));
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    shell
}

async fn analysis(shell: &LiveShell, request: &AnalyzeRequest) -> AnalysisView {
    let bytes = commands::analyze(shell, request).await.unwrap();
    payload::decode_message::<AnalysisView>(&bytes).unwrap().0
}

fn under(mut request: AnalyzeRequest, distribution: DistributionKey) -> AnalyzeRequest {
    request.model.distribution = distribution;
    request
}

/// L2's place in the comparison row: its POP, or why it has none.
fn l2(view: &AnalysisView) -> (Option<f64>, Option<&str>) {
    let row = &view.comparison[2];
    assert_eq!(row.key, DistributionKey::L2);
    (row.pop, row.reason.as_deref())
}

fn first_fetch() -> [String; 2] {
    [
        format!("bars UVXY {} {}", history_start(), yesterday()),
        format!("splits UVXY {} {}", history_start(), yesterday()),
    ]
}

// Check 3

#[tokio::test]
async fn m10_02_a_live_analysis_with_a_history_lists_l2_with_a_value() {
    let history = source(1_000);
    let shell = shell_with(&history).await;
    let view = analysis(&shell, &live_request(LIVE_LEGS)).await;
    let (pop, reason) = l2(&view);
    let pop = pop.expect("L2 has a POP on a live underlying");
    assert_eq!(reason, None);
    assert!(pop > 0.0 && pop < 1.0, "{pop}");
    // It is another model's answer, not L0's or L1's again.
    assert_ne!(Some(pop), view.comparison[0].pop);
    assert_ne!(Some(pop), view.comparison[1].pop);

    // And L2 can be chosen: the headline POP and the density are its own.
    let chosen = analysis(&shell, &under(live_request(LIVE_LEGS), DistributionKey::L2)).await;
    assert_eq!(chosen.pop, pop);
    assert_eq!(chosen.assumptions.distribution, "L2 historical");

    // The path statistics that follow an analysis are weighted to it too.
    let statistics = commands::statistics(
        &shell,
        &StatisticsRequest {
            analysis: under(live_request(LIVE_LEGS), DistributionKey::L2),
            target: None,
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(statistics.distribution, DistributionKey::L2);

    // Without a source a live underlying has no history, as before.
    let bare = live_shell();
    commands::load_chain(&bare, &chain_request()).await.unwrap();
    let without = analysis(&bare, &live_request(LIVE_LEGS)).await;
    assert_eq!(l2(&without), (None, Some(NO_HISTORY)));
    assert_eq!(without.scoreboard, None);
    // Everything else about the analysis is the same.
    assert_eq!(without.pop, view.pop);
    assert_eq!(without.comparison[..2], view.comparison[..2]);
}

// Check 4

#[tokio::test]
async fn m10_02_a_second_analysis_the_same_day_fetches_nothing() {
    let history = source(1_000);
    let shell = shell_with(&history).await;
    // Loading the chain asks for nothing: the first analysis does.
    assert_eq!(history.asked(), [""; 0]);
    let first = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(history.asked(), first_fetch());

    // The same legs again, other legs, another distribution, the chain
    // reloaded as it is every 30 seconds, and the statistics: nothing more.
    let again = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(l2(&again), l2(&first));
    analysis(&shell, &live_request(LIVE_F4_LEGS)).await;
    analysis(&shell, &under(live_request(LIVE_LEGS), DistributionKey::L2)).await;
    commands::load_chain(&shell, &chain_request())
        .await
        .unwrap();
    analysis(&shell, &live_request(LIVE_LEGS)).await;
    commands::statistics(
        &shell,
        &StatisticsRequest {
            analysis: live_request(LIVE_LEGS),
            target: None,
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(history.asked(), first_fetch());
}

#[tokio::test]
async fn m10_02_the_bar_cache_serves_the_next_session_and_asks_only_for_new_days() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vega.sqlite");
    let history = source(1_000);

    // The first session fetches and fills the cache.
    let shell = shell_with(&history).await;
    shell
        .attach_bar_cache(BarCache::open(&path).unwrap())
        .unwrap();
    let first = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(history.asked(), first_fetch());
    drop(shell);

    // The app restarted the same day: the same L2, and nothing fetched.
    let restarted = source(1_000);
    let shell = shell_with(&restarted).await;
    shell
        .attach_bar_cache(BarCache::open(&path).unwrap())
        .unwrap();
    let second = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(restarted.asked(), [""; 0]);
    assert_eq!(l2(&second), l2(&first));
    assert_eq!(second.scoreboard, first.scoreboard);

    // The cache holds the bars as traded, and the split beside them.
    let cache = BarCache::open(&path).unwrap();
    assert_eq!(cache.through(&uvxy()).unwrap(), Some(yesterday()));
    let held = cache.read(&uvxy()).unwrap();
    assert_eq!(
        held,
        Fetched {
            bars: history.bars.clone(),
            splits: vec![reverse_split()]
        }
    );
    drop(cache);

    // A chain dated the next day: only the day not yet held is asked for,
    // and every split again.
    let next = shell
        .load_history(&uvxy(), chain_day() + TimeDelta::days(1))
        .await;
    assert!(next.prices.is_available());
    assert_eq!(
        restarted.asked(),
        [
            format!("bars UVXY {} {}", chain_day(), chain_day()),
            format!("splits UVXY {} {}", history_start(), chain_day()),
        ]
    );
    // The same file is the archive's, at the schema this build writes.
    assert_eq!(
        Archive::open(&path).unwrap().schema_version().unwrap(),
        SCHEMA_VERSION
    );
}

#[test]
fn m10_02_a_split_reported_later_reaches_the_bars_already_held() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = BarCache::open(&dir.path().join("vega.sqlite")).unwrap();
    assert_eq!(cache.through(&uvxy()).unwrap(), None);
    assert_eq!(cache.read(&uvxy()).unwrap(), Fetched::default());

    // Bars held before anyone has reported the split.
    let split = reverse_split();
    let bars = as_traded(
        &uvxy(),
        yesterday(),
        1_000,
        23.0,
        std::slice::from_ref(&split),
    );
    let (old, new) = bars.split_at(990);
    cache
        .store(
            &uvxy(),
            &Fetched {
                bars: old.to_vec(),
                splits: Vec::new(),
            },
            old[989].date,
        )
        .unwrap();
    // The next fetch brings ten more days and the split. The held bars
    // were stored as traded, so adjusting on read puts them right.
    cache
        .store(
            &uvxy(),
            &Fetched {
                bars: new.to_vec(),
                splits: vec![split.clone()],
            },
            yesterday(),
        )
        .unwrap();
    let held = cache.read(&uvxy()).unwrap();
    assert_eq!(held.bars, bars);
    assert_eq!(held.splits, std::slice::from_ref(&split));
    assert_eq!(
        price_history(&uvxy(), held.bars, &held.splits),
        price_history(&uvxy(), bars.clone(), &[split])
    );
    // Storing a day again replaces it and duplicates nothing.
    cache
        .store(
            &uvxy(),
            &Fetched {
                bars: new.to_vec(),
                splits: vec![reverse_split()],
            },
            yesterday(),
        )
        .unwrap();
    assert_eq!(cache.read(&uvxy()).unwrap().bars.len(), 1_000);
    // Another underlying holds nothing.
    assert_eq!(
        cache.read(&Symbol::parse("SPY").unwrap()).unwrap(),
        Fetched::default()
    );
}

// Check 5

#[tokio::test]
async fn m10_02_no_bars_is_no_history_and_too_few_are_too_short() {
    // A source with nothing for this symbol.
    let empty = Arc::new(FixedHistory::default());
    let shell = shell_with(&empty).await;
    let view = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(l2(&view), (None, Some(NO_HISTORY)));
    assert_eq!(view.scoreboard, None);
    // Having none is an answer for the day too: it is not asked again.
    analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(empty.asked().len(), 2);

    // Ten days of bars: too short for the filter, which says so (M11-04).
    let few = Arc::new(FixedHistory::new(
        as_traded(&uvxy(), yesterday(), 10, 23.0, &[]),
        Vec::new(),
    ));
    let shell = shell_with(&few).await;
    let view = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(l2(&view), (None, Some(HISTORY_TOO_SHORT)));
    assert_eq!(view.scoreboard, None);
    // The rest of the analysis stands, and choosing L2 says why it cannot.
    assert!(view.comparison[0].pop.is_some());
    let refused =
        commands::analyze(&shell, &under(live_request(LIVE_LEGS), DistributionKey::L2)).await;
    let Err(IpcError::Invalid { message }) = refused else {
        panic!("L2 cannot be chosen: {refused:?}");
    };
    assert!(message.contains("about a year"), "{message}");
}

#[tokio::test]
async fn m10_02_a_fetch_that_fails_is_said_so_and_tried_again() {
    let history = source(1_000);
    history.fail_next(1);
    let shell = shell_with(&history).await;
    // The analysis still answers; L2 says the history could not be had.
    let view = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert_eq!(l2(&view), (None, Some(HISTORY_FAILED)));
    assert_eq!(view.scoreboard, None);
    assert_eq!(history.asked().len(), 1);

    // The next analysis asks again, and this time has it.
    let view = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert!(l2(&view).0.is_some());
    assert_eq!(history.asked().len(), 3);
}

// Check 6

/// L0's mean CRPS, as a share of the price at each origin, scored here on
/// `closes` at `vol` and `rate`: what the scoreboard should say.
fn l0_crps(closes: &[f64], vol: f64, rate: f64) -> (f64, usize) {
    let years = SCORE_HORIZON as f64 / 252.0;
    let record = score_model("L0", closes, SCORE_HORIZON, |t| {
        if t < WARM_UP {
            return None;
        }
        let forward = closes[t] * (rate * years).exp();
        Some(Box::new(Lognormal::new(forward, vol, years).ok()?) as Box<dyn TerminalDistribution>)
    });
    let shares: Vec<f64> = record
        .scores
        .iter()
        .map(|s| s.crps / closes[s.origin])
        .collect();
    (
        shares.iter().sum::<f64>() / shares.len() as f64,
        shares.len(),
    )
}

fn row(board: &ScoreboardView, key: DistributionKey) -> &vega_desktop::dto::ScoreRowView {
    board
        .rows
        .iter()
        .find(|r| r.key == key)
        .unwrap_or_else(|| panic!("no {key:?} row: {board:?}"))
}

#[tokio::test]
async fn m10_02_the_live_scoreboard_scores_l0_and_l2_on_the_underlyings_own_closes() {
    let history = source(1_000);
    let shell = shell_with(&history).await;
    let request = live_request(LIVE_LEGS);
    let view = analysis(&shell, &request).await;
    let board = view.scoreboard.as_ref().expect("a live scoreboard");

    assert_eq!(board.horizon_days as usize, SCORE_HORIZON);
    let first = history.bars[0].date;
    assert_eq!(
        board.source,
        format!("UVXY's daily closes from {first}, split-adjusted")
    );
    // L0 and L2: there are no past surfaces to score L1 on, nor L3. And
    // L4 since M11-09, UVXY being marked a volatility ETP.
    let mut keys: Vec<DistributionKey> = board.rows.iter().map(|r| r.key).collect();
    keys.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(
        keys,
        [
            DistributionKey::L0,
            DistributionKey::L2,
            DistributionKey::L4
        ]
    );
    // Best CRPS first.
    assert!(board.rows[0].crps <= board.rows[1].crps);

    // L0's row is the lognormal at the analysis's vol scored on the
    // adjusted closes: the closes M3-04's adjustment gives these bars.
    let prices = price_history(&uvxy(), history.bars.clone(), &history.splits);
    let closes = &prices.value().unwrap().closes;
    let vol = commands::resolve(&shell, &request)
        .unwrap()
        .request
        .market
        .vol;
    let rate = shell.rates().baseline().rate;
    let (crps, origins) = l0_crps(closes, vol, rate);
    let l0 = row(board, DistributionKey::L0);
    assert!((l0.crps - crps).abs() < 1e-12, "{} vs {crps}", l0.crps);
    assert_eq!(l0.origins as usize, origins);
    assert!(origins >= 30, "{origins}");
    assert_eq!(l0.scored_from, None);
    // Scored on the bars as traded it would be another number: the split
    // is a tenfold day there.
    let raw: Vec<f64> = history.bars.iter().map(|b| b.close.as_f64()).collect();
    assert!((l0_crps(&raw, vol, rate).0 - crps).abs() > 1e-3);

    // L2 is scored at the same origins, refitted on the returns before each.
    let l2 = row(board, DistributionKey::L2);
    assert_eq!(l2.origins, l0.origins);
    assert!(l2.crps.is_finite() && l2.crps > 0.0);
    assert!(l2.log_score.is_finite());
    assert_ne!(l2.crps, l0.crps);
    eprintln!(
        "m10_02: live scoreboard over {origins} origins: L0 CRPS {:.4}, L2 CRPS {:.4}",
        l0.crps, l2.crps
    );

    // Another strategy on the same chain reads the same board.
    let other = analysis(&shell, &live_request(LIVE_F4_LEGS)).await;
    assert_eq!(
        row(other.scoreboard.as_ref().unwrap(), DistributionKey::L2),
        l2
    );
}

#[tokio::test]
async fn m10_02_a_history_too_short_to_score_has_l2_and_no_scoreboard() {
    // A year and three days: enough for the filter's 250 returns (M11-04),
    // and no day after the year of warm-up with a month still ahead of it.
    let history = source(255);
    let shell = shell_with(&history).await;
    let view = analysis(&shell, &live_request(LIVE_LEGS)).await;
    assert!(l2(&view).0.is_some());
    assert_eq!(view.scoreboard, None);
}

// Ten years of bars, as a real underlying has: what the first analysis of
// a day costs, scoreboard included. Slow unoptimised, so it runs with the
// release checks.

#[tokio::test]
#[ignore = "release-only: run by `cargo xtask verify --full` in release mode"]
async fn m10_02_release_ten_years_of_bars_give_l2_and_a_scoreboard() {
    let history = source(2_700);
    let shell = shell_with(&history).await;
    let start = std::time::Instant::now();
    let first = analysis(&shell, &live_request(LIVE_LEGS)).await;
    let first_took = start.elapsed();
    let start = std::time::Instant::now();
    let second = analysis(&shell, &live_request(LIVE_LEGS)).await;
    eprintln!(
        "m10_02: live analysis on 2,700 bars: first {first_took:?} (history filtered, L2 scored), then {:?}",
        start.elapsed()
    );
    assert!(l2(&first).0.is_some());
    let board = first.scoreboard.as_ref().expect("a live scoreboard");
    // (2,700 − 252 warm-up) / 21 non-overlapping origins, less the last
    // whose outcome has not happened.
    assert!(row(board, DistributionKey::L0).origins >= 110);
    assert_eq!(second.scoreboard, first.scoreboard);
    assert_eq!(history.asked(), first_fetch());
}
