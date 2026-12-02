//! Plan unit M1-08: the snapshot archive. Check numbers refer to
//! docs/PLAN.md. Every check runs on a temporary SQLite file.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use vega_analytics::baseline::{AtmIv, Baseline, ExpiryBaseline, Rates, baseline};
use vega_app::ports::Clock;
use vega_desktop::archive::{JobOutcome, due, run_due};
use vega_desktop::codegen::fixture_broker;
use vega_desktop::commands::{STALE_AFTER, Shell};
use vega_desktop::rates::RateTable;
use vega_desktop::store::{Archive, Archived, SCHEMA_VERSION, StoreError};
use vega_domain::{
    ChainEntry, ChainSnapshot, Environment, NaiveDate, Stat, Symbol, TimeDelta, Timestamp,
};
use vega_testkit::fixtures::uvxy_chain;

const F3_RATES: Rates = Rates {
    rate: 0.04,
    carry_yield: 0.0,
};

/// A fresh, empty file path in its own temporary folder.
struct TempDb {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn temp_db() -> TempDb {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    TempDb { _dir: dir, path }
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn time(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

/// Rows in each table, in a fixed order.
fn counts(path: &Path) -> [i64; 4] {
    let conn = Connection::open(path).unwrap();
    ["snapshots", "expiries", "quotes", "archive_runs"].map(|table| {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    })
}

/// Every row of every table, as text: what "as it was" means for check 6.
fn contents(path: &Path) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut out = Vec::new();
    for table in ["snapshots", "expiries", "quotes", "archive_runs"] {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2, 3"))
            .unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let cells: Vec<String> = (0..columns)
                .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                .collect();
            out.push(format!("{table}: {}", cells.join(" | ")));
        }
    }
    out
}

/// The schema as SQLite records it, and the version.
fn schema(path: &Path) -> (Vec<String>, i64) {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT type, name, coalesce(sql, '') FROM sqlite_master ORDER BY name")
        .unwrap();
    let rows = stmt
        .query_map([], |r| {
            Ok(format!(
                "{} {} {}",
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let version = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    (rows, version)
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
            quote: vega_domain::Quote::new(row.quote.bid().value(), row.quote.ask().value(), as_of)
                .unwrap(),
        })
        .collect();
    ChainSnapshot::new(chain.underlying().clone(), as_of, chain.spot(), entries).unwrap()
}

/// `chain`'s baseline with the 30-day IV replaced.
fn with_iv30(chain: &ChainSnapshot, iv30: Stat<f64>) -> Baseline {
    Baseline {
        iv30,
        ..baseline(chain, F3_RATES, STALE_AFTER)
    }
}

#[test]
fn m1_08_1_migrations_reach_the_current_version_and_a_second_run_changes_nothing() {
    let db = temp_db();
    let archive = Archive::open(&db.path).unwrap();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    drop(archive);

    let (tables, version) = schema(&db.path);
    assert_eq!(version, SCHEMA_VERSION);
    for table in ["snapshots", "expiries", "quotes", "archive_runs"] {
        assert!(
            tables
                .iter()
                .any(|t| t.starts_with(&format!("table {table} "))),
            "no table {table}"
        );
    }
    let bytes = std::fs::read(&db.path).unwrap();

    let again = Archive::open(&db.path).unwrap();
    assert_eq!(again.schema_version().unwrap(), SCHEMA_VERSION);
    drop(again);
    assert_eq!(schema(&db.path), (tables, version));
    assert_eq!(std::fs::read(&db.path).unwrap(), bytes);
}

#[test]
fn m1_08_1_a_file_from_a_newer_build_is_refused() {
    let db = temp_db();
    Connection::open(&db.path)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    assert!(matches!(
        Archive::open(&db.path),
        Err(StoreError::NewerSchema { found }) if found == SCHEMA_VERSION + 1
    ));
}

#[test]
fn m1_08_2_f3_reads_back_with_equal_decimals_and_bitwise_floats() {
    let db = temp_db();
    let mut archive = Archive::open(&db.path).unwrap();
    let chain = uvxy_chain().snapshot;
    let figures = baseline(&chain, F3_RATES, STALE_AFTER);
    assert_eq!(
        archive.archive(&chain, &figures, F3_RATES).unwrap(),
        Archived::Inserted
    );

    let back = archive.read(&uvxy(), chain.as_of()).unwrap().unwrap();
    assert_eq!(back.chain, chain);
    assert_eq!(back.chain.len(), 164);
    for (read, written) in back.chain.slices().iter().zip(chain.slices()) {
        for right in [vega_domain::Right::Call, vega_domain::Right::Put] {
            for (r, w) in read.side(right).rows().zip(written.side(right).rows()) {
                // Equal and written the same way: 0.000170 stays 0.000170.
                assert_eq!(
                    r.quote.bid().value().to_string(),
                    w.quote.bid().value().to_string()
                );
                assert_eq!(
                    r.quote.ask().value().to_string(),
                    w.quote.ask().value().to_string()
                );
            }
        }
    }

    let bits = |x: f64| x.to_bits();
    assert_eq!(bits(back.rates.rate), bits(F3_RATES.rate));
    assert_eq!(bits(back.rates.carry_yield), bits(F3_RATES.carry_yield));
    assert_eq!(
        back.iv30.value().map(|v| bits(*v)),
        figures.iv30.value().map(|v| bits(*v))
    );
    assert_eq!(back.expiries.len(), 2);
    for (read, written) in back.expiries.iter().zip(&figures.expiries) {
        assert_eq!((read.expiry, read.days), (written.expiry, written.days));
        let pair = |a: &AtmIv| (bits(a.forward), bits(a.vol));
        assert_eq!(
            read.atm_iv.value().map(pair),
            written.atm_iv.value().map(pair)
        );
    }
}

#[test]
fn m1_08_2_unavailable_figures_read_back_with_their_reasons() {
    let db = temp_db();
    let mut archive = Archive::open(&db.path).unwrap();
    let chain = uvxy_chain().snapshot;
    let mut figures = with_iv30(&chain, Stat::unavailable("no_atm_iv"));
    figures.expiries[1] = ExpiryBaseline {
        atm_iv: Stat::unavailable("no_atm_quote"),
        ..figures.expiries[1].clone()
    };
    archive.archive(&chain, &figures, F3_RATES).unwrap();

    let back = archive.read(&uvxy(), chain.as_of()).unwrap().unwrap();
    assert_eq!(back.iv30, Stat::unavailable("no_atm_iv"));
    assert!(back.expiries[0].atm_iv.is_available());
    assert_eq!(back.expiries[1].atm_iv, Stat::unavailable("no_atm_quote"));
    assert!(
        archive
            .read(&uvxy(), chain.as_of() + TimeDelta::seconds(1))
            .unwrap()
            .is_none()
    );
}

#[test]
fn m1_08_3_archiving_the_same_chain_twice_leaves_row_counts_unchanged() {
    let db = temp_db();
    let mut archive = Archive::open(&db.path).unwrap();
    let chain = uvxy_chain().snapshot;
    let figures = baseline(&chain, F3_RATES, STALE_AFTER);

    archive.archive(&chain, &figures, F3_RATES).unwrap();
    let once = counts(&db.path);
    assert_eq!(once, [1, 2, 164, 0]);

    // Same underlying and as-of, even with different figures: kept once.
    let other = with_iv30(&chain, Stat::Value(0.5));
    assert_eq!(
        archive.archive(&chain, &other, F3_RATES).unwrap(),
        Archived::AlreadyArchived
    );
    assert_eq!(counts(&db.path), once);
    let kept = archive.read(&uvxy(), chain.as_of()).unwrap().unwrap();
    assert_eq!(kept.iv30, figures.iv30);
}

#[test]
fn m1_08_4_atm_iv_series_has_one_value_per_archived_day_ascending() {
    let db = temp_db();
    let mut archive = Archive::open(&db.path).unwrap();
    // Written out of order, two chains on 30 Nov, and a day with no IV.
    let chains = [
        ("2026-12-01T21:00:00Z", Stat::Value(0.95)),
        ("2026-11-30T15:00:00Z", Stat::Value(0.90)),
        ("2026-11-27T21:00:00Z", Stat::Value(1.00)),
        ("2026-11-30T21:15:00Z", Stat::Value(0.92)),
        ("2026-12-02T21:00:00Z", Stat::unavailable("no_atm_iv")),
        // 01:00 UTC on 3 Dec is still 2 Dec in New York, and this chain is
        // the day's latest; the day's IV comes from the latest that has one.
        ("2026-12-03T01:00:00Z", Stat::unavailable("no_atm_iv")),
    ];
    for (at, iv30) in chains {
        let chain = f3_at(time(at));
        archive
            .archive(&chain, &with_iv30(&chain, iv30), F3_RATES)
            .unwrap();
    }

    let day = |d| NaiveDate::from_str(d).unwrap();
    assert_eq!(
        archive.atm_iv_series(&uvxy(), 1).unwrap(),
        [
            (day("2026-11-27"), Some(1.00)),
            (day("2026-11-30"), Some(0.92)),
            (day("2026-12-01"), Some(0.95)),
            (day("2026-12-02"), None),
        ]
    );
    assert!(
        archive
            .atm_iv_series(&Symbol::parse("VXX").unwrap(), 1)
            .unwrap()
            .is_empty()
    );
}

/// A clock the test moves.
#[derive(Clone)]
struct SteppedClock(Arc<Mutex<Timestamp>>);

impl Clock for SteppedClock {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap()
    }
}

#[test]
fn m1_08_5_stepped_from_friday_to_tuesday_jobs_run_friday_monday_and_tuesday() {
    let db = temp_db();
    let archive = Mutex::new(Archive::open(&db.path).unwrap());
    // Friday 27 Nov 2026, 00:00 New York (05:00 UTC), hourly to Tuesday.
    let start = time("2026-11-27T05:00:00Z");
    let clock = SteppedClock(Arc::new(Mutex::new(start)));
    let shell = Shell::with_account(clock.clone(), Environment::Paper, Some(fixture_broker()));

    let mut ran = Vec::new();
    for hour in 0..(5 * 24) {
        let now = start + TimeDelta::hours(hour);
        *clock.0.lock().unwrap() = now;
        let outcomes = tauri::async_runtime::block_on(run_due(&shell, &archive));
        for outcome in outcomes {
            match outcome {
                JobOutcome::Archived { day, archived, .. } => ran.push((now, day, archived)),
                JobOutcome::Failed { message, .. } => panic!("a job failed: {message}"),
            }
        }
    }

    let day = |d| NaiveDate::from_str(d).unwrap();
    let days: Vec<NaiveDate> = ran.iter().map(|(_, d, _)| *d).collect();
    assert_eq!(
        days,
        [day("2026-11-27"), day("2026-11-30"), day("2026-12-01")]
    );
    // Each at the first tick at or after 16:15 New York: 17:00, i.e. 22:00 UTC.
    for (now, day, _) in &ran {
        assert_eq!(*now, time(&format!("{day}T22:00:00Z")));
    }
    // The fixture broker always lists the same chain, so it is kept once.
    let outcomes: Vec<Archived> = ran.iter().map(|(_, _, a)| *a).collect();
    assert_eq!(
        outcomes,
        [
            Archived::Inserted,
            Archived::AlreadyArchived,
            Archived::AlreadyArchived
        ]
    );
    let archive = archive.into_inner().unwrap();
    assert_eq!(archive.runs(&uvxy()).unwrap(), days);
    assert_eq!(counts(&db.path)[0], 1);
}

#[test]
fn m1_08_5_the_schedule_rule() {
    let ny = |text: &str| time(text);
    // Friday 16:14:59 and 16:15 New York (21:14:59 and 21:15 UTC in November).
    assert_eq!(due(ny("2026-11-27T21:14:59Z"), None), None);
    let friday = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
    assert_eq!(due(ny("2026-11-27T21:15:00Z"), None), Some(friday));
    assert_eq!(due(ny("2026-11-27T23:00:00Z"), Some(friday)), None);
    // Saturday evening, and Sunday: never.
    assert_eq!(due(ny("2026-11-28T23:00:00Z"), Some(friday)), None);
    assert_eq!(due(ny("2026-11-29T23:00:00Z"), Some(friday)), None);
    // 23:30 New York on Friday is 04:30 UTC on Saturday: still Friday's job.
    assert_eq!(due(ny("2026-11-28T04:30:00Z"), None), Some(friday));
    // Summer time: 16:15 New York is 20:15 UTC.
    let july = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap();
    assert_eq!(due(ny("2026-07-01T20:15:00Z"), None), Some(july));
}

#[test]
fn m1_08_6_a_write_that_fails_midway_leaves_the_database_as_it_was() {
    let db = temp_db();
    let mut archive = Archive::open(&db.path).unwrap();
    let first = f3_at(time("2026-11-27T21:00:00Z"));
    archive
        .archive(&first, &baseline(&first, F3_RATES, STALE_AFTER), F3_RATES)
        .unwrap();
    let before = contents(&db.path);

    // Fail the insert of one quote, well after the snapshot and expiry rows
    // and dozens of quotes have been written in the same transaction.
    Connection::open(&db.path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER fail_midway BEFORE INSERT ON quotes
             WHEN NEW.strike = '30' AND NEW.kind = 'put'
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        )
        .unwrap();
    let second = f3_at(time("2026-11-30T21:00:00Z"));
    let result = archive.archive(&second, &baseline(&second, F3_RATES, STALE_AFTER), F3_RATES);
    assert!(
        matches!(&result, Err(StoreError::Sqlite(e)) if e.to_string().contains("injected failure")),
        "{result:?}"
    );

    assert_eq!(contents(&db.path), before);
    assert!(archive.read(&uvxy(), second.as_of()).unwrap().is_none());
    assert!(archive.read(&uvxy(), first.as_of()).unwrap().is_some());
}

#[test]
fn m1_08_figures_for_another_chain_are_refused() {
    let db = temp_db();
    let mut archive = Archive::open(&db.path).unwrap();
    let chain = uvxy_chain().snapshot;
    let rates = RateTable::built_in("a test").baseline();
    let mut figures = baseline(&chain, rates, STALE_AFTER);
    figures.expiries.pop();
    assert!(matches!(
        archive.archive(&chain, &figures, rates),
        Err(StoreError::FiguresMismatch)
    ));
    assert_eq!(counts(&db.path), [0, 0, 0, 0]);
}
