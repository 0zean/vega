//! Plan unit M8-06: the option quote stream, through the shell to the
//! screen's event. Check numbers refer to docs/PLAN.md. The frames the
//! stream sends when its subscriptions change are checked in
//! `crates/vega-alpaca/tests/m8_06_subscriptions.rs`, and what the screen
//! does with the events in `apps/desktop/ui/tests/quotes.test.tsx`.
//!
//! The stream here is scripted: vega-alpaca's mock, real websockets over
//! in-memory pipes, on Tokio's paused clock. So "within one 100 ms window"
//! is exact virtual time, and nothing touches the network.

#[path = "../../../../crates/vega-alpaca/tests/stream_support/mod.rs"]
mod stream_support;

use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmpv::Value;
use stream_support::*;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use vega_alpaca::Credentials;
use vega_alpaca::stream::{QuoteStream, StreamConfig};
use vega_desktop::codegen::{FixedBroker, StoppedClock, fixture_broker};
use vega_desktop::commands::{Shell, load_chain};
use vega_desktop::dto::{ChainRequest, IpcError, QuoteCellView, QuoteEvent, QuoteWatchRequest};
use vega_desktop::quotes::{self, Watched, follow, subscriptions};
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Environment, Expiry, OccSymbol, Price, Quote,
    Right, Strike, Symbol, TimeDelta, Timestamp,
};

type LiveShell = Shell<StoppedClock, FixedBroker>;

const DEC_25C: &str = "UVXY261218C00025000";
const JAN_30C: &str = "UVXY270115C00030000";
/// Contracts the fixture chain does not list.
const DEC_35C: &str = "UVXY261218C00035000";
const DEC_40C: &str = "UVXY261218C00040000";
const SPY_PUT: &str = "SPY261218P00650000";

fn uvxy() -> Symbol {
    Symbol::parse("UVXY").unwrap()
}

/// A shell with keys, holding the fixture broker's UVXY chain.
async fn live_shell() -> Arc<LiveShell> {
    let clock = StoppedClock(Timestamp::from_timestamp(1_795_000_000, 0).unwrap());
    let shell = Shell::with_account(clock, Environment::Paper, Some(fixture_broker()));
    reload(&shell).await;
    Arc::new(shell)
}

/// The 30-second poll: the chain loaded again from the broker.
async fn reload(shell: &LiveShell) -> vega_desktop::dto::ChainView {
    let request = ChainRequest {
        underlying: "UVXY".into(),
        include_nonstandard: false,
    };
    load_chain(shell, &request).await.unwrap()
}

fn held(shell: &LiveShell) -> Arc<ChainSnapshot> {
    shell.live().latest(&uvxy()).unwrap()
}

fn watch(shell: &LiveShell, underlying: &str, legs: &[&str]) {
    let request = QuoteWatchRequest {
        underlying: underlying.into(),
        legs: legs.iter().map(|l| l.to_string()).collect(),
    };
    quotes::watch(shell, &request).unwrap();
}

/// What the screen has been sent, and when on the paused clock.
#[derive(Clone)]
struct Screen {
    start: Instant,
    events: Arc<Mutex<Vec<(Duration, QuoteEvent)>>>,
    changed: Arc<Notify>,
}

impl Screen {
    fn events(&self) -> Vec<QuoteEvent> {
        self.timed().into_iter().map(|(_, e)| e).collect()
    }

    fn timed(&self) -> Vec<(Duration, QuoteEvent)> {
        self.events.lock().unwrap().clone()
    }

    /// The snapshots sent so far: when, the chain's as-of, and the quotes.
    fn snapshots(&self) -> Vec<(Duration, String, Vec<QuoteCellView>)> {
        self.timed()
            .into_iter()
            .filter_map(|(at, event)| match event {
                QuoteEvent::Quotes { as_of, quotes, .. } => Some((at, as_of, quotes)),
                QuoteEvent::Status { .. } => None,
            })
            .collect()
    }

    /// Whether the stream was streaming, each time it said.
    fn statuses(&self) -> Vec<bool> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                QuoteEvent::Status { streaming } => Some(streaming),
                QuoteEvent::Quotes { .. } => None,
            })
            .collect()
    }

    async fn until(&self, condition: impl Fn(&Screen) -> bool) {
        loop {
            let changed = self.changed.notified();
            if condition(self) {
                return;
            }
            changed.await;
        }
    }
}

/// The shell following `server`'s stream, as the running app does.
fn following(shell: &Arc<LiveShell>, server: &MockStream) -> (Screen, JoinHandle<()>) {
    let screen = Screen {
        start: Instant::now(),
        events: Arc::default(),
        changed: Arc::default(),
    };
    let stream = QuoteStream::new(
        server.clone(),
        Credentials::new(KEY_ID, SECRET_KEY),
        StreamConfig::default(),
    );
    let (shell, sink) = (Arc::clone(shell), screen.clone());
    let task = tokio::spawn(async move {
        let emit = move |event: QuoteEvent| {
            sink.events
                .lock()
                .unwrap()
                .push((sink.start.elapsed(), event));
            sink.changed.notify_waiters();
        };
        follow(&shell, &stream, &emit).await;
    });
    (screen, task)
}

/// One frame holding one quote, in cents so the prices are exact.
fn tick(symbol: &str, bid_cents: u32, ask_cents: u32, at: Timestamp) -> Message {
    frame(vec![quote(
        symbol,
        f64::from(bid_cents) / 100.0,
        f64::from(ask_cents) / 100.0,
        ext_time(at),
    )])
}

fn cell(symbol: &str, bid: f64, ask: f64) -> QuoteCellView {
    QuoteCellView {
        symbol: symbol.into(),
        bid,
        ask,
        stale: false,
    }
}

fn rfc3339(at: Timestamp) -> String {
    // As the shell writes every instant: to the second.
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// The quote symbols of each subscription frame a connection was sent,
/// with its action.
fn subscription_frames(server: &MockStream, connection: usize) -> Vec<(String, Vec<String>)> {
    server.connections()[connection]
        .frames
        .iter()
        .skip(1)
        .map(|frame| {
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
            let symbols = get("quotes")
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_string())
                .collect();
            (get("action").as_str().unwrap().to_string(), symbols)
        })
        .collect()
}

fn texts(symbols: &[OccSymbol]) -> Vec<String> {
    symbols.iter().map(ToString::to_string).collect()
}

fn occ(symbol: &str) -> OccSymbol {
    OccSymbol::parse(symbol).unwrap()
}

// Check 1

#[tokio::test(start_paused = true)]
async fn m8_06_1_fifty_ticks_inside_one_window_reach_the_screen_as_one_snapshot() {
    let shell = live_shell().await;
    let as_of = held(&shell).as_of();
    // Fifty ticks for a leg on screen, a millisecond apart on the tape,
    // all arriving at once.
    let ticks: Vec<Message> = (1..=50u32)
        .map(|i| {
            tick(
                DEC_25C,
                100 + i,
                110 + i,
                as_of + TimeDelta::milliseconds(i64::from(i)),
            )
        })
        .collect();
    let server = MockStream::new([Script::serve(ticks, End::Hold)]);
    watch(&shell, "UVXY", &[DEC_25C, JAN_30C]);
    let (screen, task) = following(&shell, &server);

    screen.until(|s| !s.snapshots().is_empty()).await;
    let snapshots = screen.snapshots();
    assert_eq!(snapshots.len(), 1);
    let (at, event_as_of, quotes) = &snapshots[0];
    // Within one window of the first tick, which came at time zero.
    assert!(*at <= Duration::from_millis(100), "{at:?}");
    // One quote: the last tick's.
    assert_eq!(quotes, &[cell(DEC_25C, 1.50, 1.60)]);
    assert_eq!(*event_as_of, rfc3339(as_of + TimeDelta::milliseconds(50)));
    // The chain the shell holds has it too, so the next analysis is on it.
    let chain = held(&shell);
    let dec25 = chain
        .get(
            Expiry::from_ymd(2026, 12, 18).unwrap(),
            Strike::new(Decimal::from(25)).unwrap(),
            Right::Call,
        )
        .unwrap();
    assert_eq!(
        dec25.quote.bid().value(),
        Decimal::from_str("1.50").unwrap()
    );
    assert_eq!(chain.as_of(), as_of + TimeDelta::milliseconds(50));

    // Nothing more comes of those fifty.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(screen.snapshots().len(), 1);
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn m8_06_1_ticks_in_two_windows_are_two_snapshots_a_window_apart() {
    let shell = live_shell().await;
    let as_of = held(&shell).as_of();
    let server = MockStream::new([
        Script::serve(
            vec![
                tick(DEC_25C, 150, 160, as_of + TimeDelta::seconds(1)),
                tick(JAN_30C, 140, 150, as_of + TimeDelta::seconds(1)),
            ],
            End::Drop,
        ),
        // After the one-second backoff: the second window.
        Script::serve(
            vec![tick(DEC_25C, 151, 161, as_of + TimeDelta::seconds(2))],
            End::Hold,
        ),
    ]);
    watch(&shell, "UVXY", &[DEC_25C, JAN_30C]);
    let (screen, task) = following(&shell, &server);

    screen.until(|s| s.snapshots().len() == 2).await;
    let snapshots = screen.snapshots();
    // Both contracts of the first window, in symbol order.
    assert_eq!(
        snapshots[0].2,
        [cell(DEC_25C, 1.50, 1.60), cell(JAN_30C, 1.40, 1.50)]
    );
    assert_eq!(snapshots[1].2, [cell(DEC_25C, 1.51, 1.61)]);
    assert!(snapshots[0].0 <= Duration::from_millis(100));
    assert!(snapshots[1].0 - snapshots[0].0 >= Duration::from_millis(100));
    task.abort();
}

// Check 2

/// 1,200 contracts: calls and puts at 200 strikes, 1 to 200, on three
/// expiries, with spot at 100.
fn wide_chain() -> ChainSnapshot {
    let at = Timestamp::from_str("2026-11-27T20:00:00Z").unwrap();
    let one = Decimal::from(1);
    let expiries = [(2026, 12, 18), (2027, 1, 15), (2027, 3, 19)];
    let entries = expiries.into_iter().flat_map(|(y, m, d)| {
        (1..=200u32).flat_map(move |strike| {
            [Right::Call, Right::Put].map(|right| ChainEntry {
                contract: Contract::standard(
                    uvxy(),
                    Expiry::from_ymd(y, m, d).unwrap(),
                    Strike::new(Decimal::from(strike)).unwrap(),
                    right,
                ),
                quote: Quote::new(one, one + one, at).unwrap(),
            })
        })
    });
    ChainSnapshot::new(uvxy(), at, Price::parse("100").unwrap(), entries).unwrap()
}

#[test]
fn m8_06_2_subscriptions_are_the_legs_then_strikes_outward_from_the_money_up_to_1000() {
    let chain = wide_chain();
    assert_eq!(chain.len(), 1_200);
    // Two legs far from the money, where no nearness would reach them.
    let legs = [occ("UVXY261218C00001000"), occ("UVXY270319P00200000")];
    let chosen = subscriptions(&chain, &legs);

    assert_eq!(chosen.len(), 1_000);
    for leg in &legs {
        assert!(chosen.contains(leg), "{leg}");
    }
    // The rest are the nearest the money: no contract left out is nearer
    // than one taken, in any expiry.
    let spot = Decimal::from(100);
    let distance = |s: &OccSymbol| (s.strike().value() - spot).abs();
    let farthest_taken = chosen
        .iter()
        .filter(|s| !legs.contains(s))
        .map(distance)
        .max()
        .unwrap();
    let mut left_out = 0;
    for slice in chain.slices() {
        for side in [slice.calls(), slice.puts()] {
            for row in side.rows() {
                let c = row.contract;
                let symbol =
                    OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike).unwrap();
                if !chosen.contains(&symbol) {
                    left_out += 1;
                    assert!(distance(&symbol) >= farthest_taken, "{symbol}");
                }
            }
        }
    }
    assert_eq!(left_out, 200);
    // Each expiry is taken outward from the money: its strikes are one
    // unbroken run around 100 (the far legs aside).
    for expiry in [(2026, 12, 18), (2027, 1, 15), (2027, 3, 19)] {
        let expiry = Expiry::from_ymd(expiry.0, expiry.1, expiry.2).unwrap();
        let mut strikes: Vec<Decimal> = chosen
            .iter()
            .filter(|s| s.expiry() == expiry && s.right() == Right::Call && !legs.contains(s))
            .map(|s| s.strike().value())
            .collect();
        strikes.sort();
        let (low, high) = (strikes[0], strikes[strikes.len() - 1]);
        assert!(low < spot && spot < high);
        assert_eq!(
            Decimal::from(strikes.len() as u64),
            high - low + Decimal::from(1)
        );
    }
    // The same every time, whatever order the legs come in.
    assert_eq!(
        subscriptions(&chain, &[legs[1].clone(), legs[0].clone()]),
        chosen
    );

    // A chain that fits is taken whole, with the legs it does not list.
    let small = ChainSnapshot::clone(&wide_chain_of(40));
    let all = subscriptions(&small, &legs);
    assert_eq!(all.len(), 40 * 2 * 3 + 2);
}

/// [`wide_chain`] cut to its first `strikes` strikes above 80.
fn wide_chain_of(strikes: u32) -> ChainSnapshot {
    let chain = wide_chain();
    let mut entries = Vec::new();
    for slice in chain.slices() {
        for side in [slice.calls(), slice.puts()] {
            for row in side.rows() {
                let strike = row.contract.strike.value();
                if strike > Decimal::from(80) && strike <= Decimal::from(80 + strikes) {
                    entries.push(ChainEntry {
                        contract: row.contract.clone(),
                        quote: row.quote,
                    });
                }
            }
        }
    }
    ChainSnapshot::new(uvxy(), chain.as_of(), chain.spot(), entries).unwrap()
}

#[tokio::test(start_paused = true)]
async fn m8_06_2_changing_a_leg_or_the_symbol_changes_only_what_is_subscribed() {
    let shell = live_shell().await;
    let chain = held(&shell);
    let server = MockStream::new([Script::serve(vec![], End::Hold)]);
    // A leg the chain does not list is streamed all the same.
    watch(&shell, "UVXY", &[DEC_25C, DEC_35C]);
    let (_screen, task) = following(&shell, &server);

    server
        .until(|log| log.connections.first().is_some_and(|c| c.frames.len() == 2))
        .await;
    let first = subscriptions(&chain, &[occ(DEC_25C), occ(DEC_35C)]);
    assert_eq!(first.len(), chain.len() + 1);
    assert_eq!(
        subscription_frames(&server, 0),
        [("subscribe".to_string(), texts(&first))]
    );

    // The leg moves to another strike: one goes, one comes.
    watch(&shell, "UVXY", &[DEC_25C, DEC_40C]);
    server
        .until(|log| log.connections[0].frames.len() == 4)
        .await;
    assert_eq!(
        subscription_frames(&server, 0)[1..],
        [
            ("unsubscribe".to_string(), vec![DEC_35C.to_string()]),
            ("subscribe".to_string(), vec![DEC_40C.to_string()]),
        ]
    );

    // Another symbol, whose chain is not held: all of UVXY goes, and the
    // new legs come.
    watch(&shell, "SPY", &[SPY_PUT]);
    server
        .until(|log| log.connections[0].frames.len() == 6)
        .await;
    let second = subscriptions(&chain, &[occ(DEC_25C), occ(DEC_40C)]);
    assert_eq!(
        subscription_frames(&server, 0)[3..],
        [
            ("unsubscribe".to_string(), texts(&second)),
            ("subscribe".to_string(), vec![SPY_PUT.to_string()]),
        ]
    );
    // Saying the same again asks for nothing.
    watch(&shell, "SPY", &[SPY_PUT]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(server.connections()[0].frames.len(), 6);
    assert_eq!(server.attempts().len(), 1);
    task.abort();
}

#[test]
fn m8_06_2_a_watch_names_a_symbol_and_occ_legs_or_is_refused() {
    let shell: Shell<StoppedClock> = Shell::new(StoppedClock(
        Timestamp::from_timestamp(1_795_000_000, 0).unwrap(),
    ));
    let ask = |underlying: &str, legs: &[&str]| {
        quotes::watch(
            &shell,
            &QuoteWatchRequest {
                underlying: underlying.into(),
                legs: legs.iter().map(|l| l.to_string()).collect(),
            },
        )
    };
    assert!(matches!(ask("UV XY", &[]), Err(IpcError::Invalid { .. })));
    assert!(matches!(
        ask("UVXY", &["not a contract"]),
        Err(IpcError::Invalid { .. })
    ));
    assert_eq!(shell.quotes().wanted(), None);
    ask(" uvxy ", &[DEC_25C]).unwrap();
    assert_eq!(
        shell.quotes().wanted(),
        Some(Watched {
            underlying: uvxy(),
            legs: vec![occ(DEC_25C)],
        })
    );
    quotes::unwatch(&shell);
    assert_eq!(shell.quotes().wanted(), None);
}

// Check 3

#[tokio::test(start_paused = true)]
async fn m8_06_3_a_poll_older_than_a_streamed_quote_does_not_overwrite_it() {
    let shell = live_shell().await;
    let before = reload(&shell).await;
    let as_of = held(&shell).as_of();
    let streamed_at = as_of + TimeDelta::seconds(1);
    let server = MockStream::new([Script::serve(
        vec![tick(DEC_25C, 200, 210, streamed_at)],
        End::Hold,
    )]);
    watch(&shell, "UVXY", &[DEC_25C]);
    let (screen, task) = following(&shell, &server);
    screen.until(|s| !s.snapshots().is_empty()).await;

    // The poll: the broker's chain again, whose quotes are the older ones.
    let after = reload(&shell).await;
    let call =
        |view: &vega_desktop::dto::ChainView| view.expiries[0].strikes[1].call.clone().unwrap();
    assert_eq!(call(&before), cell(DEC_25C, 1.55, 1.65));
    assert_eq!(call(&after), cell(DEC_25C, 2.00, 2.10));
    assert_eq!(after.as_of, rfc3339(streamed_at));
    // Every other quote is the poll's.
    assert_eq!(after.expiries[0].strikes[0], before.expiries[0].strikes[0]);
    assert_eq!(after.expiries[1].strikes, before.expiries[1].strikes);
    assert_eq!(after.spot, before.spot);
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn m8_06_3_a_streamed_quote_older_than_the_one_held_changes_nothing() {
    let shell = live_shell().await;
    let chain = held(&shell);
    let server = MockStream::new([Script::serve(
        vec![
            tick(DEC_25C, 200, 210, chain.as_of() - TimeDelta::days(1)),
            // And one for a contract the chain does not list.
            tick(DEC_35C, 10, 20, chain.as_of() + TimeDelta::seconds(1)),
        ],
        End::Hold,
    )]);
    watch(&shell, "UVXY", &[DEC_25C, DEC_35C]);
    let (screen, task) = following(&shell, &server);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(screen.snapshots().is_empty());
    assert!(Arc::ptr_eq(&held(&shell), &chain));
    task.abort();
}

// Check 5

#[tokio::test(start_paused = true)]
async fn m8_06_5_a_dropped_stream_says_so_and_a_reconnection_resumes_with_the_same_subscriptions() {
    let shell = live_shell().await;
    let as_of = held(&shell).as_of();
    let server = MockStream::new([
        Script::serve(
            vec![tick(DEC_25C, 150, 160, as_of + TimeDelta::seconds(1))],
            End::Drop,
        ),
        Script::serve(
            vec![tick(DEC_25C, 152, 162, as_of + TimeDelta::seconds(3))],
            End::Hold,
        ),
    ]);
    watch(&shell, "UVXY", &[DEC_25C]);
    let (screen, task) = following(&shell, &server);

    screen.until(|s| s.snapshots().len() == 2).await;
    // Not streaming until connected; streaming; dropped; streaming again.
    assert_eq!(screen.statuses(), [false, true, false, true]);
    // While it was down the poll carried on, and was not undone.
    let events = screen.events();
    let dropped = events
        .iter()
        .rposition(|e| *e == QuoteEvent::Status { streaming: false })
        .unwrap();
    let resumed = events
        .iter()
        .rposition(|e| *e == QuoteEvent::Status { streaming: true })
        .unwrap();
    assert!(dropped < resumed);
    assert!(matches!(events[resumed + 1], QuoteEvent::Quotes { .. }));
    assert_eq!(screen.snapshots()[1].2, [cell(DEC_25C, 1.52, 1.62)]);

    // The second connection came after the backoff and asked for exactly
    // what the first did.
    assert_eq!(server.attempts().len(), 2);
    assert_eq!(server.attempts()[1], Duration::from_secs(1));
    let subscribed = subscription_frames(&server, 0);
    assert_eq!(subscribed.len(), 1);
    assert_eq!(subscription_frames(&server, 1), subscribed);
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn m8_06_5_while_the_stream_is_down_the_poll_still_loads_the_chain() {
    let shell = live_shell().await;
    // No connection can be opened at all.
    let server = MockStream::new(std::iter::repeat_n(Script::Refuse, 4));
    watch(&shell, "UVXY", &[DEC_25C]);
    let (screen, task) = following(&shell, &server);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(screen.statuses(), [false]);
    assert!(screen.snapshots().is_empty());
    // The poll answers as it always did.
    let view = reload(&shell).await;
    assert_eq!(view.underlying, "UVXY");
    assert_eq!(server.attempts().len(), 3);
    task.abort();
}

#[tokio::test(start_paused = true)]
async fn m8_06_5_refused_keys_leave_the_screen_polling_until_it_watches_again() {
    let shell = live_shell().await;
    let server = MockStream::new([Script::reject(402, "auth failed")]);
    watch(&shell, "UVXY", &[DEC_25C]);
    let (screen, task) = following(&shell, &server);
    tokio::time::sleep(Duration::from_secs(60)).await;
    // It is not tried again and again on keys that were refused.
    assert_eq!(server.attempts().len(), 1);
    assert_eq!(screen.statuses(), [false]);

    // The next live strategy put on screen tries once more.
    quotes::unwatch(&shell);
    tokio::time::sleep(Duration::from_millis(10)).await;
    watch(&shell, "UVXY", &[DEC_25C]);
    screen.until(|s| s.statuses() == [false, false, true]).await;
    assert_eq!(server.attempts().len(), 2);
    task.abort();
}

// Check 7

#[tokio::test(start_paused = true)]
async fn m8_06_7_an_offline_fixture_opens_no_stream() {
    let shell = live_shell().await;
    let server = MockStream::new([]);
    let (screen, task) = following(&shell, &server);
    // An offline fixture is analysed, and nothing is watched.
    let request = vega_desktop::codegen::request("iron_condor");
    vega_desktop::commands::analyze(&shell, &request)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert!(server.attempts().is_empty());
    assert!(screen.events().is_empty());

    // A live strategy opens it; going back offline closes it.
    watch(&shell, "UVXY", &[DEC_25C]);
    screen.until(|s| s.statuses() == [false, true]).await;
    assert_eq!(server.attempts().len(), 1);
    quotes::unwatch(&shell);
    // The server sees the client go: its connection reads to the end.
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(server.attempts().len(), 1);
    assert_eq!(screen.statuses(), [false, true]);
    task.abort();
}
