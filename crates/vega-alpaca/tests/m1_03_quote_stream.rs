//! Plan unit M1-03: option quote stream. Check numbers refer to
//! docs/PLAN.md.
//!
//! Checks run against the mock stream in `stream_support/`: real websockets
//! over in-memory pipes, on Tokio's paused clock. The last test connects the
//! real connector to a loopback socket to prove what goes on the wire.

mod stream_support;

use std::str::FromStr;
use std::time::Duration;

use rmpv::Value;
use stream_support::*;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use vega_alpaca::stream::{
    QUOTE_SUBSCRIPTION_LIMIT, QuoteStream, StreamConfig, StreamError, WebSocketConnector,
    select_quote_symbols,
};
use vega_alpaca::{Credentials, StreamStats};
use vega_domain::{Decimal, OccSymbol, QuoteUpdate, Timestamp};

const LEGS: [&str; 2] = ["UVXY261218C00025000", "UVXY270115C00030000"];

fn occ(text: &str) -> OccSymbol {
    OccSymbol::parse(text).unwrap()
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn time(text: &str) -> Timestamp {
    Timestamp::from_str(text).unwrap()
}

fn keys() -> Credentials {
    Credentials::new(KEY_ID, SECRET_KEY)
}

struct Running {
    task: JoinHandle<Result<(), StreamError>>,
    updates: mpsc::Receiver<QuoteUpdate>,
    stats: std::sync::Arc<StreamStats>,
}

fn start(server: &MockStream, symbols: &[&str]) -> Running {
    let stream = QuoteStream::new(server.clone(), keys(), StreamConfig::default());
    let stats = stream.stats();
    let symbols: Vec<OccSymbol> = symbols.iter().map(|s| occ(s)).collect();
    let (sender, updates) = mpsc::channel(64);
    let task = tokio::spawn(async move { stream.run(&symbols, sender).await });
    Running {
        task,
        updates,
        stats,
    }
}

async fn next(running: &mut Running) -> QuoteUpdate {
    running.updates.recv().await.expect("the stream ended")
}

fn binary(frame: &ClientFrame) -> &Value {
    match frame {
        ClientFrame::Binary(value) => value,
        other => panic!("expected a msgpack frame, got {other:?}"),
    }
}

fn get<'a>(value: &'a Value, key: &str) -> &'a Value {
    value
        .as_map()
        .unwrap()
        .iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .map(|(_, v)| v)
        .unwrap_or_else(|| panic!("no `{key}` in {value}"))
}

fn subscribed_quotes(frame: &ClientFrame) -> Vec<String> {
    let value = binary(frame);
    assert_eq!(get(value, "action").as_str(), Some("subscribe"));
    get(value, "quotes")
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

fn seconds(times: &[Duration]) -> Vec<u64> {
    times.iter().map(Duration::as_secs).collect()
}

// Check 1

#[tokio::test(start_paused = true)]
async fn m1_03_authenticates_then_subscribes_with_msgpack_frames_only() {
    let server = MockStream::new([Script::serve(vec![], End::Hold)]);
    let running = start(&server, &LEGS);

    server
        .until(|log| log.connections.first().is_some_and(|c| c.frames.len() == 2))
        .await;

    let frames = &server.connections()[0].frames;
    let auth = binary(&frames[0]);
    assert_eq!(get(auth, "action").as_str(), Some("auth"));
    assert_eq!(get(auth, "key").as_str(), Some(KEY_ID));
    assert_eq!(get(auth, "secret").as_str(), Some(SECRET_KEY));
    assert_eq!(subscribed_quotes(&frames[1]), LEGS);
    assert!(frames.iter().all(|f| matches!(f, ClientFrame::Binary(_))));
    running.task.abort();
}

#[tokio::test(start_paused = true)]
async fn m1_03_debug_output_never_shows_the_keys() {
    let stream = QuoteStream::new(MockStream::new([]), keys(), StreamConfig::default());
    for text in [format!("{stream:?}"), format!("{stream:#?}")] {
        assert!(
            !text.contains(KEY_ID) && !text.contains(SECRET_KEY),
            "{text}"
        );
    }
}

// Check 2

#[tokio::test(start_paused = true)]
async fn m1_03_three_quote_frames_give_three_exact_updates_in_order() {
    let at = [
        "2026-11-27T20:59:58.123456789Z",
        "2026-11-27T20:59:58.5Z",
        "2026-11-27T20:59:59.000000001Z",
    ];
    let server = MockStream::new([Script::serve(
        vec![
            frame(vec![quote(LEGS[0], 2.15, 2.25, ext_time(time(at[0])))]),
            frame(vec![quote(LEGS[1], 1.4, 1.55, ext_time(time(at[1])))]),
            frame(vec![quote(LEGS[0], 2.1, 2.2, ext_time(time(at[2])))]),
        ],
        End::Hold,
    )]);
    let mut running = start(&server, &LEGS);

    let expected = [
        (LEGS[0], "2.15", "2.25", at[0]),
        (LEGS[1], "1.4", "1.55", at[1]),
        (LEGS[0], "2.1", "2.2", at[2]),
    ];
    for (symbol, bid, ask, at) in expected {
        let update = next(&mut running).await;
        assert_eq!(update.symbol, occ(symbol));
        assert_eq!(update.quote.bid().value().to_string(), bid);
        assert_eq!(update.quote.ask().value().to_string(), ask);
        assert_eq!(update.quote.at(), time(at));
    }
    assert_eq!(running.stats.malformed(), 0);
    running.task.abort();
}

#[tokio::test(start_paused = true)]
async fn m1_03_batched_quotes_and_every_timestamp_form_are_read() {
    let at = time("2026-11-27T20:59:58.25Z");
    let packed_64 = {
        let packed = (u64::from(at.timestamp_subsec_nanos()) << 34) | at.timestamp() as u64;
        Value::Ext(-1, packed.to_be_bytes().to_vec())
    };
    let whole_second = time("2026-11-27T20:59:58Z");
    let packed_32 = Value::Ext(-1, (whole_second.timestamp() as u32).to_be_bytes().to_vec());
    let server = MockStream::new([Script::serve(
        vec![frame(vec![
            quote(LEGS[0], 2.15, 2.25, ext_time(at)),
            quote(LEGS[0], 2.15, 2.25, packed_64),
            quote(LEGS[0], 2.15, 2.25, packed_32),
            quote(LEGS[0], 2.15, 2.25, "2026-11-27T20:59:58.25Z".into()),
        ])],
        End::Hold,
    )]);
    let mut running = start(&server, &LEGS);

    let mut times = Vec::new();
    for _ in 0..4 {
        times.push(next(&mut running).await.quote.at());
    }
    assert_eq!(times, [at, at, whole_second, at]);
    running.task.abort();
}

#[tokio::test(start_paused = true)]
async fn m1_03_prices_sent_as_f32_or_integers_keep_their_written_value() {
    let t = ext_time(time("2026-11-27T20:59:58Z"));
    let base = quote(LEGS[0], 0.0, 0.0, t);
    let as_f32 = with(
        with(base.clone(), "bp", Some(Value::F32(0.1))),
        "ap",
        Some(Value::F32(0.15)),
    );
    let as_int = with(with(base, "bp", Some(3.into())), "ap", Some(4.into()));
    let server = MockStream::new([Script::serve(vec![frame(vec![as_f32, as_int])], End::Hold)]);
    let mut running = start(&server, &LEGS);

    let first = next(&mut running).await.quote;
    assert_eq!(
        (first.bid().value(), first.ask().value()),
        (dec("0.1"), dec("0.15"))
    );
    let second = next(&mut running).await.quote;
    assert_eq!(
        (second.bid().value(), second.ask().value()),
        (dec("3"), dec("4"))
    );
    running.task.abort();
}

// Check 3

#[tokio::test(start_paused = true)]
async fn m1_03_dropped_socket_reconnects_after_backoff_and_resubscribes() {
    let t = || ext_time(time("2026-11-27T20:59:58Z"));
    let server = MockStream::new([
        Script::serve(
            vec![frame(vec![quote(LEGS[0], 2.15, 2.25, t())])],
            End::Drop,
        ),
        Script::serve(vec![frame(vec![quote(LEGS[1], 1.4, 1.55, t())])], End::Hold),
    ]);
    let mut running = start(&server, &LEGS);

    assert_eq!(next(&mut running).await.symbol, occ(LEGS[0]));
    assert_eq!(next(&mut running).await.symbol, occ(LEGS[1]));

    assert_eq!(seconds(&server.attempts()), [0, 1]);
    server
        .until(|log| log.connections.get(1).is_some_and(|c| c.frames.len() == 2))
        .await;
    let connections = server.connections();
    assert_eq!(
        subscribed_quotes(&connections[1].frames[1]),
        subscribed_quotes(&connections[0].frames[1])
    );
    assert_eq!(
        get(binary(&connections[1].frames[0]), "action").as_str(),
        Some("auth")
    );
    assert_eq!(running.stats.reconnects(), 1);
    running.task.abort();
}

#[tokio::test(start_paused = true)]
async fn m1_03_backoff_doubles_while_failing_and_resets_after_a_subscription() {
    let server = MockStream::new([
        Script::Refuse,
        Script::Refuse,
        Script::Refuse,
        Script::serve(vec![], End::Drop),
        Script::serve(vec![], End::Drop),
    ]);
    let running = start(&server, &LEGS);

    server.until(|log| log.attempts.len() == 6).await;
    // Refused at 0, 1 and 3; the fourth attempt, at 7, subscribes and is
    // dropped, so the waits start again at one second.
    assert_eq!(seconds(&server.attempts()), [0, 1, 3, 7, 8, 9]);
    running.task.abort();
}

#[tokio::test(start_paused = true)]
async fn m1_03_a_retryable_server_error_reconnects() {
    let server = MockStream::new([Script::serve(
        vec![error_frame(500, "internal error")],
        End::Hold,
    )]);
    let running = start(&server, &LEGS);

    server.until(|log| log.attempts.len() == 2).await;
    assert_eq!(seconds(&server.attempts()), [0, 1]);
    running.task.abort();
}

// Check 4

/// Every strike from 10 to 134.5 in steps of 0.5 for calls and puts on two
/// expiries (1,000 contracts), plus a far call at 200: 1,001 in all.
fn many_contracts() -> Vec<OccSymbol> {
    let mut all = Vec::new();
    for expiry in ["261218", "270115"] {
        for right in ['C', 'P'] {
            for half_points in 20..=269 {
                let thousandths = half_points * 500;
                all.push(occ(&format!("UVXY{expiry}{right}{thousandths:08}")));
            }
        }
    }
    all.push(occ("UVXY270115C00200000"));
    let distinct: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(distinct.len(), 1_001);
    all
}

#[test]
fn m1_03_selection_keeps_every_leg_and_the_strikes_nearest_the_forward() {
    let candidates = many_contracts();
    // A far leg that nearness alone would never pick, and a leg not in the
    // candidates at all.
    let legs = [occ("UVXY270115C00200000"), occ("UVXY261218P00005000")];
    let forward = dec("27.30");

    let chosen =
        select_quote_symbols(&legs, &candidates, forward, QUOTE_SUBSCRIPTION_LIMIT).unwrap();

    assert_eq!(chosen.len(), QUOTE_SUBSCRIPTION_LIMIT);
    for leg in &legs {
        assert!(chosen.contains(leg), "{leg} dropped");
    }
    // 998 places remain for the 1,000 other candidates, so the two farthest
    // from 27.30 are left out. All four contracts at 134.5 are equally far;
    // the tie goes to the earlier expiry, so January's two are the ones cut.
    let left_out: Vec<String> = candidates
        .iter()
        .filter(|c| !chosen.contains(c))
        .map(OccSymbol::to_string)
        .collect();
    assert_eq!(left_out, ["UVXY270115C00134500", "UVXY270115P00134500"]);
}

#[test]
fn m1_03_selection_is_identical_whatever_the_input_order() {
    let candidates = many_contracts();
    let legs = vec![occ(LEGS[0]), occ(LEGS[1])];
    let forward = dec("25");
    let reference = select_quote_symbols(&legs, &candidates, forward, 1_000).unwrap();

    // A seeded shuffle, repeated: the same answer every time, including
    // the ties at equal distance above and below the forward.
    let mut state: u64 = 0x5EED_0000_0000_0001;
    let mut next_random = move || {
        // xorshift64: a fixed seed, so every run shuffles the same way.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..32 {
        let mut shuffled = candidates.clone();
        let mut shuffled_legs = legs.clone();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, (next_random() % (i as u64 + 1)) as usize);
        }
        shuffled_legs.reverse();
        assert_eq!(
            select_quote_symbols(&shuffled_legs, &shuffled, forward, 1_000).unwrap(),
            reference
        );
    }
}

#[test]
fn m1_03_selection_under_the_limit_keeps_everything_and_refuses_too_many_legs() {
    let candidates: Vec<OccSymbol> = many_contracts().into_iter().take(10).collect();
    let chosen = select_quote_symbols(&[occ(LEGS[0])], &candidates, dec("25"), 1_000).unwrap();
    assert_eq!(chosen.len(), 11);

    let legs = many_contracts();
    assert_eq!(
        select_quote_symbols(&legs, &[], dec("25"), 1_000),
        Err(StreamError::TooManySymbols {
            requested: 1_001,
            limit: 1_000
        })
    );
}

#[tokio::test(start_paused = true)]
async fn m1_03_more_symbols_than_the_limit_are_refused_before_connecting() {
    let server = MockStream::new([]);
    let stream = QuoteStream::new(server.clone(), keys(), StreamConfig::default());
    let (sender, _updates) = mpsc::channel(1);

    let result = stream.run(&many_contracts(), sender).await;

    assert_eq!(
        result,
        Err(StreamError::TooManySymbols {
            requested: 1_001,
            limit: 1_000
        })
    );
    assert!(server.attempts().is_empty());
}

// Check 5

#[tokio::test(start_paused = true)]
async fn m1_03_authentication_error_is_typed_and_stops_reconnecting() {
    let server = MockStream::new([Script::reject(402, "auth failed")]);
    let running = start(&server, &LEGS);

    let result = running.task.await.unwrap();

    assert_eq!(
        result,
        Err(StreamError::AuthFailed {
            message: "auth failed".to_string()
        })
    );
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(server.attempts().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn m1_03_errors_reconnecting_cannot_fix_stop_the_stream() {
    for (code, msg) in [
        (406, "connection limit exceeded"),
        (409, "insufficient subscription"),
        (405, "symbol limit exceeded"),
    ] {
        let server = MockStream::new([Script::reject(code, msg)]);
        let result = start(&server, &LEGS).task.await.unwrap();
        assert_eq!(
            result,
            Err(StreamError::Rejected {
                code,
                message: msg.to_string()
            })
        );
        assert_eq!(server.attempts().len(), 1, "{code}");
    }
}

// Check 6

#[tokio::test(start_paused = true)]
async fn m1_03_malformed_frame_is_counted_and_skipped_and_the_stream_continues() {
    let t = || ext_time(time("2026-11-27T20:59:58Z"));
    let no_bid = with(quote(LEGS[0], 2.15, 2.25, t()), "bp", None);
    let server = MockStream::new([Script::serve(
        vec![
            frame(vec![quote(LEGS[0], 2.15, 2.25, t())]),
            Message::Binary(vec![0xc1].into()),
            Message::Binary(vec![0x92, 0x01].into()),
            Message::Text("[{\"T\":\"q\"}]".into()),
            frame(vec![no_bid]),
            frame(vec![quote("UVXY261218X00025000", 2.15, 2.25, t())]),
            frame(vec![quote(LEGS[0], -1.0, 2.25, t())]),
            frame(vec![quote(LEGS[1], 1.4, 1.55, t())]),
        ],
        End::Hold,
    )]);
    let mut running = start(&server, &LEGS);

    assert_eq!(next(&mut running).await.symbol, occ(LEGS[0]));
    assert_eq!(next(&mut running).await.symbol, occ(LEGS[1]));
    assert_eq!(running.stats.malformed(), 6);
    assert_eq!(server.attempts().len(), 1);
    running.task.abort();
}

#[tokio::test(start_paused = true)]
async fn m1_03_the_stream_ends_quietly_when_the_receiver_is_dropped() {
    let t = || ext_time(time("2026-11-27T20:59:58Z"));
    let server = MockStream::new([Script::serve(
        vec![
            frame(vec![quote(LEGS[0], 2.15, 2.25, t())]),
            frame(vec![quote(LEGS[1], 1.4, 1.55, t())]),
        ],
        End::Hold,
    )]);
    let mut running = start(&server, &LEGS);
    next(&mut running).await;
    drop(running.updates);

    assert_eq!(running.task.await.unwrap(), Ok(()));
    assert_eq!(server.attempts().len(), 1);
}

// The real connector, on a loopback socket and the real clock.

#[tokio::test]
// The handshake callback's signature, large error type included, is tungstenite's.
#[allow(clippy::result_large_err)]
async fn m1_03_websocket_connector_asks_for_msgpack_and_sends_binary_frames() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        use futures_util::{SinkExt, StreamExt};
        let (io, _) = listener.accept().await.unwrap();
        let mut content_type = None;
        let mut socket = tokio_tungstenite::accept_hdr_async(
            io,
            |request: &tokio_tungstenite::tungstenite::handshake::server::Request, response| {
                content_type = request
                    .headers()
                    .get("content-type")
                    .map(|v| v.to_str().unwrap().to_string());
                Ok(response)
            },
        )
        .await
        .unwrap();
        socket.send(control("success", "connected")).await.unwrap();
        let mut received = Vec::new();
        while received.len() < 2 {
            match socket.next().await.unwrap().unwrap() {
                Message::Binary(bytes) => {
                    received.push(rmpv::decode::read_value(&mut &bytes[..]).unwrap());
                    if received.len() == 1 {
                        socket
                            .send(control("success", "authenticated"))
                            .await
                            .unwrap();
                    }
                }
                Message::Text(text) => panic!("the client sent text: {text}"),
                _ => {}
            }
        }
        let t = ext_time(time("2026-11-27T20:59:58Z"));
        socket
            .send(frame(vec![quote(LEGS[0], 2.15, 2.25, t)]))
            .await
            .unwrap();
        (content_type, received, socket)
    });

    let url = url::Url::parse(&format!("ws://{address}/v1beta1/opra")).unwrap();
    let stream = QuoteStream::new(
        WebSocketConnector::new(url),
        keys(),
        StreamConfig::default(),
    );
    let (sender, mut updates) = mpsc::channel(4);
    let task = tokio::spawn(async move { stream.run(&[occ(LEGS[0])], sender).await });

    let update = updates.recv().await.unwrap();
    assert_eq!(update.quote.bid().value(), dec("2.15"));
    let (content_type, received, _socket) = server.await.unwrap();
    assert_eq!(content_type.as_deref(), Some("application/msgpack"));
    assert_eq!(get(&received[0], "action").as_str(), Some("auth"));
    assert_eq!(get(&received[1], "action").as_str(), Some("subscribe"));
    task.abort();
}
