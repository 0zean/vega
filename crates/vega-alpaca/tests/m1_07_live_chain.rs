//! Plan unit M1-07, check 6: the live chain as Alpaca supplies it. Spot
//! comes from the stock snapshot, and option snapshots are joined to listed
//! contracts on their OCC symbol. Runs against the in-memory mock server.

mod support;

use std::str::FromStr;

use support::{CHAIN_PATH, CONTRACTS_PATH, MockServer, client, ok, uvxy};
use vega_alpaca::mapping::{self, Problem, UnderlyingTrade};
use vega_alpaca::{MappingError, RestError};
use vega_app::chain::{LiveChains, Series};
use vega_domain::{Decimal, Deliverable, Price, Timestamp};

const SNAPSHOTS: &str = include_str!("../../../fixtures/alpaca/chain_snapshots.json");
const CONTRACTS: &str = include_str!("../../../fixtures/alpaca/chain_contracts.json");
const STOCK: &str = include_str!("../../../fixtures/alpaca/stock_snapshot.json");
const STOCK_PATH: &str = "/v2/stocks/UVXY/snapshot";

fn time(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

fn serve_chain() -> MockServer {
    let server = MockServer::new();
    server.script(CHAIN_PATH, [ok(SNAPSHOTS)]);
    server.script(STOCK_PATH, [ok(STOCK)]);
    server.script(CONTRACTS_PATH, [ok(CONTRACTS)]);
    server
}

#[test]
fn m1_07_6_spot_is_the_stock_snapshots_latest_trade() {
    assert_eq!(
        mapping::stock_snapshot(STOCK).unwrap(),
        UnderlyingTrade {
            price: Price::new(Decimal::from_str("23.41").unwrap()).unwrap(),
            at: time("2026-11-27T21:14:03.871226112Z"),
        }
    );
    assert_eq!(
        mapping::stock_snapshot(r#"{"latestTrade": {"t": "2026-11-27T21:14:03Z"}}"#),
        Err(MappingError {
            field: "latestTrade.p".into(),
            problem: Problem::Missing,
        })
    );
    assert_eq!(
        mapping::stock_snapshot(r#"{"symbol": "UVXY"}"#)
            .unwrap_err()
            .field,
        "latestTrade"
    );
}

#[tokio::test(start_paused = true)]
async fn m1_07_6_the_listing_joins_snapshots_to_contracts_on_the_occ_symbol() {
    let server = serve_chain();
    let listing = client(&server).chain_listing(&uvxy()).await.unwrap();

    // 12 standard contracts and the adjusted UVXY1 call. The Jan 35 call has
    // a quote but no listing, and the Dec 35 put a listing but no quote.
    assert_eq!(listing.entries.len(), 13);
    let symbols: Vec<String> = listing
        .entries
        .iter()
        .map(|e| e.symbol.to_string())
        .collect();
    assert!(!symbols.contains(&"UVXY270115C00035000".to_string()));
    assert!(!symbols.contains(&"UVXY261218P00035000".to_string()));
    let adjusted: Vec<_> = listing
        .entries
        .iter()
        .filter(|e| e.contract.deliverable == Deliverable::NonStandard)
        .map(|e| e.symbol.to_string())
        .collect();
    assert_eq!(adjusted, ["UVXY1261218C00025000"]);

    assert_eq!(
        listing.spot,
        Price::new(Decimal::from_str("23.41").unwrap()).unwrap()
    );
    // Dated by the latest option quote, not the after-hours stock trade.
    assert_eq!(listing.as_of, time("2026-11-27T20:59:51.5Z"));

    let received = server.received();
    let stock = received.iter().find(|r| r.path() == STOCK_PATH).unwrap();
    assert_eq!(stock.query("feed").as_deref(), Some("sip"));
    let contracts = received
        .iter()
        .find(|r| r.path() == CONTRACTS_PATH)
        .unwrap();
    assert_eq!(
        contracts.query("expiration_date_gte").as_deref(),
        Some("2026-12-18")
    );
    assert_eq!(
        contracts.query("expiration_date_lte").as_deref(),
        Some("2027-01-15")
    );
    assert_eq!(received.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn m1_07_6_the_client_is_a_live_chain_source() {
    let server = serve_chain();
    let chain = LiveChains::new()
        .load(&client(&server), &uvxy(), Series::All)
        .await
        .unwrap();

    assert_eq!(chain.snapshot.len(), 12);
    assert_eq!(chain.snapshot.expiries().count(), 2);
    assert_eq!(chain.nonstandard.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn m1_07_6_an_empty_chain_asks_for_no_contracts() {
    let server = MockServer::new();
    server.script(
        CHAIN_PATH,
        [ok(r#"{"snapshots": {}, "next_page_token": null}"#)],
    );
    server.script(STOCK_PATH, [ok(STOCK)]);
    let listing = client(&server).chain_listing(&uvxy()).await.unwrap();

    assert!(listing.entries.is_empty());
    assert_eq!(listing.as_of, time("2026-11-27T21:14:03.871226112Z"));
    assert!(server.received().iter().all(|r| r.path() != CONTRACTS_PATH));
}

#[tokio::test(start_paused = true)]
async fn m1_07_6_an_unknown_underlying_is_rejected_with_alpacas_words() {
    let server = MockServer::new();
    server.script(
        CHAIN_PATH,
        [ok(r#"{"snapshots": {}, "next_page_token": null}"#)],
    );
    let error = client(&server).chain_listing(&uvxy()).await.unwrap_err();
    assert_eq!(
        error,
        RestError::Rejected {
            status: 404,
            message: "not found".into()
        }
    );
}
