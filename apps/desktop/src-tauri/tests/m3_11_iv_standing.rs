//! Plan unit M3-11, desktop side: `load_chain` reads the archive's IV
//! history and reports where today's IV30 stands. The figures themselves
//! are checked in `vega-analytics`'s `m3_11_iv_history`.

use vega_analytics::baseline::{Baseline, Rates, baseline};
use vega_desktop::codegen::{StoppedClock, fixture_broker, fixture_chain_listing};
use vega_desktop::commands::{STALE_AFTER, Shell, load_chain};
use vega_desktop::dto::ChainRequest;
use vega_desktop::store::Archive;
use vega_domain::{ChainEntry, ChainSnapshot, Environment, Quote, Stat, TimeDelta, Timestamp};
use vega_testkit::fixtures::uvxy_chain;

const F3_RATES: Rates = Rates {
    rate: 0.04,
    carry_yield: 0.0,
};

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

fn with_iv30(chain: &ChainSnapshot, iv30: Stat<f64>) -> Baseline {
    Baseline {
        iv30,
        // History the live figure can be ranked against: since M8-02 that
        // is the market model's method, and only rows of it count.
        iv_method: vega_analytics::baseline::IV_METHOD_MODEL,
        ..baseline(chain, F3_RATES, STALE_AFTER)
    }
}

fn request() -> ChainRequest {
    ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: false,
    }
}

#[tokio::test]
async fn m3_11_load_chain_reports_iv_standing_from_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let mut archive = Archive::open(&dir.path().join("vega.sqlite")).unwrap();
    let today = fixture_chain_listing().as_of;
    // Four earlier sessions, one without an IV, and one more chain today
    // that must not count as history.
    let days = [
        (7, Stat::Value(0.80)),
        (4, Stat::Value(1.20)),
        (3, Stat::unavailable("no_atm_iv")),
        (2, Stat::Value(1.00)),
        (0, Stat::Value(0.50)),
    ];
    for (back, iv30) in days {
        let as_of = today - TimeDelta::days(back) - TimeDelta::hours(1);
        let chain = f3_at(as_of);
        archive
            .archive(&chain, &with_iv30(&chain, iv30), F3_RATES)
            .unwrap();
    }

    let shell = Shell::with_account(
        StoppedClock(today),
        Environment::Paper,
        Some(fixture_broker()),
    );
    // Without an archive there is no standing.
    let bare = load_chain(&shell, &request()).await.unwrap();
    assert_eq!(bare.iv_standing, None);

    assert!(shell.attach_archive(archive).is_ok());
    let view = load_chain(&shell, &request()).await.unwrap();
    let iv30 = view.iv30.unwrap();
    let standing = view.iv_standing.expect("three days of history");
    assert_eq!(standing.lookback_days, 3);
    assert_eq!(standing.percentile, 1.0 / 3.0);
    let rank = (iv30 - 0.80) / (1.20 - 0.80);
    assert!(
        (standing.rank - rank).abs() <= 1e-12,
        "{} vs {rank}",
        standing.rank
    );

    // A second archive is refused, and the first stays.
    let other = Archive::open(&dir.path().join("other.sqlite")).unwrap();
    assert!(shell.attach_archive(other).is_err());
    assert!(shell.archive().is_some());
}
