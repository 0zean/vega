//! Plan unit M8-02, the shell's side: the chain drawer, the archive and
//! the analysis read their implied vols from the market model. Check
//! numbers refer to docs/PLAN.md; the figures themselves (checks 1 to 3)
//! are `crates/vega-analytics/tests/m8_02_atm_iv_from_model.rs`, and check
//! 5 is M0-15's comparison of the committed payloads with fresh ones.

use rusqlite::Connection;
use vega_analytics::baseline::{
    AtmSource, Baseline, IV_METHOD_MODEL, IV_METHOD_QUOTES, Rates, baseline,
};
use vega_desktop::codegen::{
    LIVE_F4_LEGS, StoppedClock, f3_shell, fixture_broker, fixture_chain_listing, live_request,
};
use vega_desktop::commands::{self, STALE_AFTER, Shell, load_chain};
use vega_desktop::dto::ChainRequest;
use vega_desktop::payload;
use vega_desktop::store::{Archive, SCHEMA_VERSION};
use vega_domain::{
    ChainEntry, ChainSnapshot, Environment, Quote, Stat, Symbol, TimeDelta, Timestamp,
};
use vega_testkit::fixtures::uvxy_chain;

const F3_RATES: Rates = Rates {
    rate: 0.04,
    carry_yield: 0.0,
};

fn block<T>(future: impl Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

/// F3 re-dated to `as_of`, every quote stamped then too.
fn f3_at(as_of: Timestamp) -> ChainSnapshot {
    let chain = uvxy_chain().snapshot;
    let entries: Vec<ChainEntry> = chain
        .slices()
        .iter()
        .flat_map(|s| [s.calls(), s.puts()])
        .flat_map(|side| side.rows())
        .map(|row| ChainEntry {
            contract: row.contract.clone(),
            quote: Quote::new(row.quote.bid().value(), row.quote.ask().value(), as_of).unwrap(),
        })
        .collect();
    ChainSnapshot::new(chain.underlying().clone(), as_of, chain.spot(), entries).unwrap()
}

/// Figures of `chain` with a stated IV30, as `iv_method` would archive them.
fn figures(chain: &ChainSnapshot, iv30: f64, iv_method: u8) -> Baseline {
    Baseline {
        iv30: Stat::Value(iv30),
        iv_method,
        ..baseline(chain, F3_RATES, STALE_AFTER)
    }
}

fn request() -> ChainRequest {
    ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: false,
    }
}

// The live figures.

#[test]
fn m8_02_the_drawer_the_analysis_and_the_model_show_one_atm_vol() {
    let shell = f3_shell(Environment::Paper, Vec::new());
    let chain = shell.live().latest(&uvxy()).unwrap();
    let figures = shell.live_baseline(&uvxy(), &chain);
    assert_eq!(figures.iv_method, IV_METHOD_MODEL);
    assert!(
        figures
            .expiries
            .iter()
            .all(|e| e.source == AtmSource::Surface)
    );

    // The drawer.
    let view = block(load_chain(&shell, &request())).unwrap();
    let drawer: Vec<f64> = view.expiries.iter().map(|e| e.atm_iv.unwrap()).collect();
    let wanted: Vec<f64> = figures
        .expiries
        .iter()
        .map(|e| e.atm_iv.value().unwrap().vol)
        .collect();
    assert_eq!(drawer, wanted);
    assert_eq!(view.iv30, figures.iv30.value().copied());
    assert!(view.expiries.iter().all(|e| !e.atm_from_quotes));

    // The model's surface at each expiry's forward, which is where it
    // comes from.
    let model = shell.market_model(&uvxy(), &chain).unwrap();
    for (e, vol) in figures.expiries.iter().zip(&wanted) {
        let years = e.days as f64 / 365.0;
        assert_eq!(model.surface().at(0.0, years).vol, *vol);
    }

    // The analysis: the L0 vol behind the distribution and the grid is the
    // first expiry's.
    let bytes = block(commands::analyze(&shell, &live_request(LIVE_F4_LEGS))).unwrap();
    let (analysis, _): (serde_json::Value, _) = payload::decode_message(&bytes).unwrap();
    assert_eq!(analysis["assumptions"]["vol"].as_f64().unwrap(), wanted[0]);
}

#[test]
fn m8_02_the_live_vol_is_no_longer_the_first_methods() {
    let shell = f3_shell(Environment::Paper, Vec::new());
    let chain = shell.live().latest(&uvxy()).unwrap();
    let model = shell.live_baseline(&uvxy(), &chain);
    let quotes = baseline(&chain, shell.rates().baseline(), STALE_AFTER);
    assert_eq!(quotes.iv_method, IV_METHOD_QUOTES);
    for (m, q) in model.expiries.iter().zip(&quotes.expiries) {
        assert_ne!(m.atm_iv.value().unwrap().vol, q.atm_iv.value().unwrap().vol);
    }
}

// Check 4

#[test]
fn m8_02_new_archive_rows_record_the_method_that_made_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vega.sqlite");
    let mut archive = Archive::open(&path).unwrap();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);

    // As the archive job writes them: the shell's figures for a live chain.
    let shell = f3_shell(Environment::Paper, Vec::new());
    let chain = shell.live().latest(&uvxy()).unwrap();
    let live = shell.live_baseline(&uvxy(), &chain);
    archive.archive(&chain, &live, F3_RATES).unwrap();
    let read = archive.read(&uvxy(), chain.as_of()).unwrap().unwrap();
    assert_eq!(read.iv_method, 2);
    assert_eq!(read.iv30, live.iv30);

    // And a row made the old way says so.
    let earlier = f3_at(chain.as_of() - TimeDelta::days(1));
    archive
        .archive(
            &earlier,
            &baseline(&earlier, F3_RATES, STALE_AFTER),
            F3_RATES,
        )
        .unwrap();
    assert_eq!(
        archive
            .read(&uvxy(), earlier.as_of())
            .unwrap()
            .unwrap()
            .iv_method,
        1
    );
    // A row from before the column existed counts as the first method.
    drop(archive);
    let conn = Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO snapshots (underlying, as_of_ns, market_date, spot, rate, carry_yield, iv30)
         VALUES ('UVXY', 1, '2026-01-02', '20', 0.04, 0.0, 0.9)",
        [],
    )
    .unwrap();
    let method: u8 = conn
        .query_row(
            "SELECT iv_method FROM snapshots WHERE as_of_ns = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(method, 1);
}

#[test]
fn m8_02_the_iv_series_holds_only_days_of_the_method_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut archive = Archive::open(&dir.path().join("vega.sqlite")).unwrap();
    let today = fixture_chain_listing().as_of;
    // (days back, IV30, method): three days the old way, two the new, and
    // one day with a chain of each.
    for (back, iv30, method) in [
        (9, 0.70, IV_METHOD_QUOTES),
        (8, 0.75, IV_METHOD_QUOTES),
        (5, 0.90, IV_METHOD_MODEL),
        (4, 1.10, IV_METHOD_QUOTES),
        (4, 1.20, IV_METHOD_MODEL),
    ] {
        // An hour apart, so the two chains of one day are two snapshots.
        let hours = i64::from(method);
        let chain = f3_at(today - TimeDelta::days(back) - TimeDelta::hours(hours));
        archive
            .archive(&chain, &figures(&chain, iv30, method), F3_RATES)
            .unwrap();
    }
    let values = |method| -> Vec<Option<f64>> {
        archive
            .atm_iv_series(&uvxy(), method)
            .unwrap()
            .into_iter()
            .map(|(_, iv)| iv)
            .collect()
    };
    assert_eq!(
        values(IV_METHOD_QUOTES),
        [Some(0.70), Some(0.75), Some(1.10)]
    );
    assert_eq!(values(IV_METHOD_MODEL), [Some(0.90), Some(1.20)]);
    assert_eq!(values(7), Vec::<Option<f64>>::new());
}

#[test]
fn m8_02_iv_standing_ranks_only_rows_of_the_live_method_and_reports_its_lookback() {
    let dir = tempfile::tempdir().unwrap();
    let mut archive = Archive::open(&dir.path().join("vega.sqlite")).unwrap();
    let today = fixture_chain_listing().as_of;
    // A long history the old way, far below today's vol, and two days the
    // new way either side of it.
    for back in 10..40 {
        let chain = f3_at(today - TimeDelta::days(back));
        archive
            .archive(&chain, &figures(&chain, 0.20, IV_METHOD_QUOTES), F3_RATES)
            .unwrap();
    }
    for (back, iv30) in [(3, 0.60), (2, 1.40)] {
        let chain = f3_at(today - TimeDelta::days(back));
        archive
            .archive(&chain, &figures(&chain, iv30, IV_METHOD_MODEL), F3_RATES)
            .unwrap();
    }

    let shell = Shell::with_account(
        StoppedClock(today),
        Environment::Paper,
        Some(fixture_broker()),
    );
    assert!(shell.attach_archive(archive).is_ok());
    let view = block(load_chain(&shell, &request())).unwrap();
    let iv30 = view.iv30.unwrap();
    let standing = view.iv_standing.expect("two days of the live method");
    // Two days, not thirty-two: the old rows are not in it.
    assert_eq!(standing.lookback_days, 2);
    let rank = (iv30 - 0.60) / (1.40 - 0.60);
    assert!((standing.rank - rank).abs() <= 1e-12, "{}", standing.rank);
    // Against the old rows it would have ranked at the top.
    assert!(standing.rank < 0.9);
    assert_eq!(standing.percentile, 0.5);
}

#[test]
fn m8_02_with_no_history_of_the_live_method_there_is_no_standing() {
    let dir = tempfile::tempdir().unwrap();
    let mut archive = Archive::open(&dir.path().join("vega.sqlite")).unwrap();
    let today = fixture_chain_listing().as_of;
    for back in 1..6 {
        let chain = f3_at(today - TimeDelta::days(back));
        archive
            .archive(&chain, &figures(&chain, 0.80, IV_METHOD_QUOTES), F3_RATES)
            .unwrap();
    }
    let shell = Shell::with_account(
        StoppedClock(today),
        Environment::Paper,
        Some(fixture_broker()),
    );
    assert!(shell.attach_archive(archive).is_ok());
    let view = block(load_chain(&shell, &request())).unwrap();
    assert!(view.iv30.is_some());
    assert_eq!(view.iv_standing, None);
}
