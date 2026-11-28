//! Plan unit M1-04: market state and coalescing. Check numbers refer to
//! docs/PLAN.md. Timing runs on Tokio's paused clock, so "inside 100 ms" is
//! exact virtual time.

use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use vega_app::market::{Applied, MarketState, MarketStats, SNAPSHOT_WINDOW, coalesce};
use vega_app::ports::SnapshotSink;
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Expiry, OccSymbol, Price, Quote, QuoteUpdate,
    Right, Strike, Symbol, TimeDelta, Timestamp,
};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

fn dec18() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).unwrap()
}

/// 20:00 UTC on 27 Nov 2026, plus `micros`.
fn at(micros: i64) -> Timestamp {
    Timestamp::from_str("2026-11-27T20:00:00Z").unwrap() + TimeDelta::microseconds(micros)
}

fn quote(bid: Decimal, ask: Decimal, when: Timestamp) -> Quote {
    Quote::new(bid, ask, when).unwrap()
}

/// 50 contracts: calls and puts at strikes 88 to 112 on 18 Dec 2026.
fn chain() -> ChainSnapshot {
    let entries = (88..=112).flat_map(|strike| {
        [Right::Call, Right::Put].map(|right| ChainEntry {
            contract: Contract::standard(
                uvxy(),
                dec18(),
                Strike::new(Decimal::from(strike)).unwrap(),
                right,
            ),
            quote: quote(dec("1.00"), dec("1.10"), at(0)),
        })
    });
    let chain = ChainSnapshot::new(uvxy(), at(0), Price::parse("100").unwrap(), entries).unwrap();
    assert_eq!(chain.len(), 50);
    chain
}

fn symbol(strike: u32, right: Right) -> OccSymbol {
    OccSymbol::new(
        uvxy(),
        dec18(),
        right,
        Strike::new(Decimal::from(strike)).unwrap(),
    )
    .unwrap()
}

fn update(symbol: OccSymbol, bid: Decimal, when: Timestamp) -> QuoteUpdate {
    QuoteUpdate {
        quote: quote(bid, bid + dec("0.10"), when),
        symbol,
    }
}

fn held(snapshot: &ChainSnapshot, strike: u32, right: Right) -> Quote {
    snapshot
        .get(dec18(), Strike::new(Decimal::from(strike)).unwrap(), right)
        .unwrap()
        .quote
}

/// Records every snapshot with the virtual time it was published.
#[derive(Default)]
struct Recorder {
    start: Option<Instant>,
    published: Mutex<Vec<(Duration, Arc<ChainSnapshot>)>>,
}

impl Recorder {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            start: Some(Instant::now()),
            published: Mutex::default(),
        })
    }

    fn published(&self) -> Vec<(Duration, Arc<ChainSnapshot>)> {
        self.published.lock().unwrap().clone()
    }
}

impl SnapshotSink for Recorder {
    fn publish(&self, snapshot: Arc<ChainSnapshot>) {
        let elapsed = self.start.unwrap().elapsed();
        self.published.lock().unwrap().push((elapsed, snapshot));
    }
}

/// Runs the market task; returns the update sender and the task.
fn start(
    sink: &Arc<Recorder>,
) -> (
    mpsc::Sender<QuoteUpdate>,
    tokio::task::JoinHandle<MarketState>,
) {
    let (sender, receiver) = mpsc::channel(4096);
    let sink = Arc::clone(sink);
    let task = tokio::spawn(async move {
        coalesce(
            MarketState::new(&chain()),
            receiver,
            SNAPSHOT_WINDOW,
            &*sink,
        )
        .await
    });
    (sender, task)
}

// Check 1

#[tokio::test(start_paused = true)]
async fn m1_04_a_burst_inside_100_ms_gives_one_snapshot_with_the_last_quotes() {
    let sink = Recorder::new();
    let (sender, task) = start(&sink);

    // 1,000 updates over the 50 contracts, ten per millisecond (Tokio's timer
    // resolution) from 0 to 99 ms: all inside the first 100 ms. Update i sets
    // contract i % 50 to a bid of i cents.
    let contracts: Vec<(u32, Right)> = (88..=112)
        .flat_map(|k| [(k, Right::Call), (k, Right::Put)])
        .collect();
    for i in 0..1_000u32 {
        let (strike, right) = contracts[(i % 50) as usize];
        let bid = Decimal::new(i64::from(i), 2);
        sender
            .send(update(symbol(strike, right), bid, at(1 + i64::from(i))))
            .await
            .unwrap();
        if i % 10 == 9 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    drop(sender);
    let state = task.await.unwrap();

    let published = sink.published();
    assert_eq!(published.len(), 1);
    let (when, snapshot) = &published[0];
    assert_eq!(*when, SNAPSHOT_WINDOW);
    for (n, (strike, right)) in contracts.iter().enumerate() {
        // The last update for contract n is i = 950 + n.
        let last = 950 + n as i64;
        let quote = held(snapshot, *strike, *right);
        assert_eq!(
            quote.bid().value(),
            Decimal::new(last, 2),
            "{strike} {right:?}"
        );
        assert_eq!(quote.at(), at(1 + last));
    }
    assert_eq!(snapshot.as_of(), at(1_000));
    assert_eq!(
        state.stats(),
        MarketStats {
            updated: 1_000,
            outside_chain: 0,
            older: 0
        }
    );
}

#[tokio::test(start_paused = true)]
async fn m1_04_bursts_further_apart_than_the_window_give_one_snapshot_each() {
    let sink = Recorder::new();
    let (sender, task) = start(&sink);

    for (i, pause_ms) in [(0, 0), (1, 30), (2, 300), (3, 10)] {
        tokio::time::sleep(Duration::from_millis(pause_ms)).await;
        let bid = Decimal::new(i, 2);
        sender
            .send(update(symbol(100, Right::Call), bid, at(1 + i)))
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    drop(sender);
    task.await.unwrap();

    // Updates at 0, 30, 330 and 340 ms: windows close at 100 and 430 ms.
    let published = sink.published();
    let times: Vec<u128> = published.iter().map(|(t, _)| t.as_millis()).collect();
    assert_eq!(times, [100, 430]);
    assert_eq!(
        held(&published[0].1, 100, Right::Call).bid().value(),
        dec("0.01")
    );
    assert_eq!(
        held(&published[1].1, 100, Right::Call).bid().value(),
        dec("0.03")
    );
}

#[tokio::test(start_paused = true)]
async fn m1_04_a_change_pending_when_the_stream_ends_is_still_published() {
    let sink = Recorder::new();
    let (sender, task) = start(&sink);
    sender
        .send(update(symbol(100, Right::Put), dec("2.5"), at(5)))
        .await
        .unwrap();
    drop(sender);
    task.await.unwrap();

    let published = sink.published();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, Duration::ZERO);
}

// Check 2

#[tokio::test(start_paused = true)]
async fn m1_04_no_updates_give_no_snapshot() {
    let sink = Recorder::new();
    let (sender, task) = start(&sink);
    tokio::time::sleep(Duration::from_secs(60)).await;
    drop(sender);
    task.await.unwrap();
    assert!(sink.published().is_empty());

    let mut state = MarketState::new(&chain());
    assert!(state.snapshot().is_none());
}

#[tokio::test(start_paused = true)]
async fn m1_04_updates_that_change_nothing_give_no_snapshot() {
    let sink = Recorder::new();
    let (sender, task) = start(&sink);
    let stranger = OccSymbol::parse("SPY261218C00600000").unwrap();
    sender
        .send(update(stranger, dec("1"), at(5)))
        .await
        .unwrap();
    // Older than the chain's own quotes.
    sender
        .send(update(symbol(100, Right::Call), dec("9"), at(-5)))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    drop(sender);
    let state = task.await.unwrap();

    assert!(sink.published().is_empty());
    assert_eq!(state.stats().outside_chain, 1);
    assert_eq!(state.stats().older, 1);
}

// Check 3

#[test]
fn m1_04_updates_for_contracts_outside_the_chain_are_dropped_and_counted() {
    let mut state = MarketState::new(&chain());
    let outside = [
        // Another underlying.
        "SPY261218C00100000",
        // Another expiry.
        "UVXY270115C00100000",
        // A strike the chain does not list.
        "UVXY261218C00150000",
        // The adjusted series on the same terms trades under another root.
        "UVXY1261218C00100000",
    ];
    for text in outside {
        let symbol = OccSymbol::parse(text).unwrap();
        assert_eq!(
            state.apply(&update(symbol, dec("7"), at(5))),
            Applied::OutsideChain,
            "{text}"
        );
    }
    assert_eq!(state.stats().outside_chain, 4);
    assert_eq!(state.stats().updated, 0);
    assert!(
        state.snapshot().is_none(),
        "a dropped update changed the market"
    );

    assert_eq!(
        state.apply(&update(symbol(100, Right::Call), dec("7"), at(5))),
        Applied::Updated
    );
    let snapshot = state.snapshot().unwrap();
    assert_eq!(held(&snapshot, 100, Right::Call).bid().value(), dec("7"));
    assert_eq!(snapshot.len(), 50);
}

// Check 4

#[test]
fn m1_04_a_snapshot_handed_out_does_not_change_when_later_updates_arrive() {
    let mut state = MarketState::new(&chain());
    state.apply(&update(symbol(100, Right::Call), dec("1.5"), at(5)));
    let first = state.snapshot().unwrap();
    let copy = (*first).clone();

    state.apply(&update(symbol(100, Right::Call), dec("2.5"), at(6)));
    state.apply(&update(symbol(95, Right::Put), dec("0.4"), at(7)));
    let second = state.snapshot().unwrap();

    assert_eq!(*first, copy);
    assert_eq!(held(&first, 100, Right::Call).bid().value(), dec("1.5"));
    assert_eq!(held(&second, 100, Right::Call).bid().value(), dec("2.5"));
    assert_eq!(held(&second, 95, Right::Put).bid().value(), dec("0.4"));
    assert_eq!(first.as_of(), at(5));
    assert_eq!(second.as_of(), at(7));
}

// Check 5

#[test]
fn m1_04_an_update_older_than_the_stored_one_is_ignored() {
    let mut state = MarketState::new(&chain());
    let call = || symbol(100, Right::Call);
    assert_eq!(
        state.apply(&update(call(), dec("2"), at(10))),
        Applied::Updated
    );
    assert_eq!(
        state.apply(&update(call(), dec("3"), at(9))),
        Applied::Older
    );
    // The same instant is not older: the later arrival wins.
    assert_eq!(
        state.apply(&update(call(), dec("4"), at(10))),
        Applied::Updated
    );

    let snapshot = state.snapshot().unwrap();
    assert_eq!(held(&snapshot, 100, Right::Call).bid().value(), dec("4"));
    assert_eq!(snapshot.as_of(), at(10));
    assert_eq!(
        state.stats(),
        MarketStats {
            updated: 2,
            outside_chain: 0,
            older: 1
        }
    );
}
