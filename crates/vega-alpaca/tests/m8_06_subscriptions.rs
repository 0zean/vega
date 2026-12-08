//! Plan unit M8-06, the adapter's side: the quote stream's subscriptions
//! change while it runs, and it says whether it is streaming. Check numbers
//! refer to docs/PLAN.md. The shell's side is
//! `apps/desktop/src-tauri/tests/m8_06_quotes.rs`.
//!
//! Checks run against the mock stream in `stream_support/`: real websockets
//! over in-memory pipes, on Tokio's paused clock.

mod stream_support;

use std::time::Duration;

use rmpv::Value;
use stream_support::*;
use tokio::sync::{mpsc, watch};
use vega_alpaca::Credentials;
use vega_alpaca::stream::{QuoteStream, StreamConfig, StreamError};
use vega_domain::{OccSymbol, QuoteUpdate, Timestamp};

const DEC_25: &str = "UVXY261218C00025000";
const DEC_30: &str = "UVXY261218C00030000";
const JAN_30: &str = "UVXY270115C00030000";
const SPY: &str = "SPY261218P00650000";

fn occ(symbols: &[&str]) -> Vec<OccSymbol> {
    symbols
        .iter()
        .map(|s| OccSymbol::parse(s).unwrap())
        .collect()
}

fn stream(server: &MockStream) -> QuoteStream<MockStream> {
    QuoteStream::new(
        server.clone(),
        Credentials::new(KEY_ID, SECRET_KEY),
        StreamConfig::default(),
    )
}

/// The action and the quote symbols of a frame the client sent.
fn subscription(frame: &ClientFrame) -> (String, Vec<String>) {
    let ClientFrame::Binary(value) = frame else {
        panic!("expected a msgpack frame, got {frame:?}");
    };
    let get = |key: &str| {
        value
            .as_map()
            .unwrap()
            .iter()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v.clone())
            .unwrap_or(Value::Nil)
    };
    let quotes = get("quotes")
        .as_array()
        .map(|symbols| {
            symbols
                .iter()
                .map(|s| s.as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default();
    (get("action").as_str().unwrap().to_string(), quotes)
}

fn sent(server: &MockStream, connection: usize) -> Vec<(String, Vec<String>)> {
    server.connections()[connection]
        .frames
        .iter()
        // The first frame of a connection is the keys.
        .skip(1)
        .map(subscription)
        .collect()
}

fn texts(symbols: &[&str]) -> Vec<String> {
    symbols.iter().map(|s| s.to_string()).collect()
}

// Check 2

#[tokio::test(start_paused = true)]
async fn m8_06_2_a_changed_set_unsubscribes_what_went_and_subscribes_what_came() {
    let server = MockStream::new([Script::serve(vec![], End::Hold)]);
    let (wanted, held) = watch::channel(occ(&[DEC_25, JAN_30]));
    let (sender, _updates) = mpsc::channel::<QuoteUpdate>(8);
    let quotes = stream(&server);
    let task = tokio::spawn(async move { quotes.follow(held, sender).await });

    server
        .until(|log| log.connections.first().is_some_and(|c| c.frames.len() == 2))
        .await;
    assert_eq!(
        sent(&server, 0),
        [("subscribe".to_string(), texts(&[DEC_25, JAN_30]))]
    );

    // One leg moved to another strike: only it changes.
    wanted.send(occ(&[DEC_30, JAN_30])).unwrap();
    server
        .until(|log| log.connections[0].frames.len() == 4)
        .await;
    assert_eq!(
        sent(&server, 0)[1..],
        [
            ("unsubscribe".to_string(), texts(&[DEC_25])),
            ("subscribe".to_string(), texts(&[DEC_30])),
        ]
    );

    // Another symbol altogether: everything goes, and its contract comes.
    wanted.send(occ(&[SPY])).unwrap();
    server
        .until(|log| log.connections[0].frames.len() == 6)
        .await;
    assert_eq!(
        sent(&server, 0)[3..],
        [
            ("unsubscribe".to_string(), texts(&[DEC_30, JAN_30])),
            ("subscribe".to_string(), texts(&[SPY])),
        ]
    );

    // The same set again sends nothing.
    wanted.send(occ(&[SPY])).unwrap();
    // Only additions: no unsubscribe frame is sent for nothing.
    wanted.send(occ(&[SPY, DEC_25])).unwrap();
    server
        .until(|log| log.connections[0].frames.len() == 7)
        .await;
    assert_eq!(
        sent(&server, 0)[5..],
        [("subscribe".to_string(), texts(&[DEC_25]))]
    );
    // It was all one connection.
    assert_eq!(server.attempts().len(), 1);
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn m8_06_2_more_than_a_connection_allows_ends_the_stream() {
    let server = MockStream::new([Script::serve(vec![], End::Hold)]);
    let (wanted, held) = watch::channel(occ(&[DEC_25]));
    let (sender, _updates) = mpsc::channel::<QuoteUpdate>(8);
    let quotes = stream(&server);
    let task = tokio::spawn(async move { quotes.follow(held, sender).await });
    server
        .until(|log| log.connections.first().is_some_and(|c| c.frames.len() == 2))
        .await;

    let too_many: Vec<OccSymbol> = (0..1_001)
        .map(|i| OccSymbol::parse(&format!("UVXY261218C{:08}", 1_000 + i * 500)).unwrap())
        .collect();
    wanted.send(too_many).unwrap();
    assert_eq!(
        task.await.unwrap(),
        Err(StreamError::TooManySymbols {
            requested: 1_001,
            limit: 1_000
        })
    );
    // Nothing was asked of the server for them.
    assert_eq!(server.connections()[0].frames.len(), 2);
}

// Check 5

#[tokio::test(start_paused = true)]
async fn m8_06_5_a_reconnection_subscribes_to_the_set_wanted_then_and_streaming_says_so() {
    let at = Timestamp::from_timestamp(1_795_000_000, 0).unwrap();
    let server = MockStream::new([
        Script::serve(
            vec![frame(vec![quote(DEC_25, 1.5, 1.6, ext_time(at))])],
            End::Drop,
        ),
        Script::serve(vec![], End::Hold),
    ]);
    let (wanted, held) = watch::channel(occ(&[DEC_25, JAN_30]));
    let (sender, mut updates) = mpsc::channel::<QuoteUpdate>(8);
    let quotes = stream(&server);
    let stats = quotes.stats();
    let mut streaming = stats.watch_streaming();
    assert!(!stats.streaming());
    let task = tokio::spawn(async move { quotes.follow(held, sender).await });

    // Subscribed, a quote, and then the socket is gone.
    assert_eq!(updates.recv().await.unwrap().symbol.to_string(), DEC_25);
    streaming.wait_for(|on| !*on).await.unwrap();
    assert!(!stats.streaming());
    // The set changes while the stream is down.
    wanted.send(occ(&[DEC_30, JAN_30])).unwrap();

    streaming.wait_for(|on| *on).await.unwrap();
    assert!(stats.streaming());
    server
        .until(|log| log.connections.get(1).is_some_and(|c| c.frames.len() == 2))
        .await;
    // After the backoff, on what is wanted now: nothing is unsubscribed on
    // a connection that never had it.
    assert_eq!(server.attempts()[1], Duration::from_secs(1));
    assert_eq!(
        sent(&server, 1),
        [("subscribe".to_string(), texts(&[DEC_30, JAN_30]))]
    );
    assert_eq!(stats.reconnects(), 1);
    task.abort();
}

// Check 7

#[tokio::test(start_paused = true)]
async fn m8_06_7_with_nothing_wanted_the_connection_asks_for_nothing() {
    let server = MockStream::new([Script::serve(vec![], End::Hold)]);
    let (wanted, held) = watch::channel(Vec::new());
    let (sender, _updates) = mpsc::channel::<QuoteUpdate>(8);
    let quotes = stream(&server);
    let task = tokio::spawn(async move { quotes.follow(held, sender).await });
    server
        .until(|log| log.connections.first().is_some_and(|c| c.frames.len() == 1))
        .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(server.connections()[0].frames.len(), 1);

    wanted.send(occ(&[DEC_25])).unwrap();
    server
        .until(|log| log.connections[0].frames.len() == 2)
        .await;
    assert_eq!(
        sent(&server, 0),
        [("subscribe".to_string(), texts(&[DEC_25]))]
    );
    task.abort();
}
