//! Plan unit M1-02: REST client. Check numbers refer to docs/PLAN.md.
//!
//! Checks run against the in-memory server in `support/` on Tokio's paused
//! clock, so every time asserted is exact virtual time. One test at the end
//! sends through the real reqwest transport to a loopback socket, to prove
//! the headers and query reach the wire. Check 5 lives in its own binary,
//! `m1_02_secrets.rs`, because it installs a log subscriber.

mod support;

use std::sync::Arc;
use std::time::Duration;

use support::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinSet;
use url::Url;
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::limiter::RateLimiter;
use vega_alpaca::{Credentials, RestClient, RestConfig, RestError};

fn seconds(received: &[Received]) -> Vec<f64> {
    received.iter().map(|r| r.at.as_secs_f64()).collect()
}

// Check 1

#[tokio::test(start_paused = true)]
async fn m1_02_three_linked_pages_take_three_requests_in_order() {
    let server = MockServer::new();
    // The second token holds the characters base64 tokens use that must be
    // escaped in a query string.
    let second = "cGFnZS+yIG9m/IDM=";
    server.script(
        CHAIN_PATH,
        [
            ok(snapshots_page(&["UVXY270115C00030000"], Some(second))),
            ok(snapshots_page(
                &[
                    "UVXY261218C00025000",
                    "UVXY261218P00025000",
                    "UVXY261218X0002",
                ],
                Some("page3"),
            )),
            ok(snapshots_page(&["UVXY261218C00030000"], None)),
        ],
    );

    let listing = client(&server).option_chain(&uvxy()).await.unwrap();

    let received = server.received();
    assert_eq!(received.len(), 3);
    let tokens: Vec<Option<String>> = received.iter().map(|r| r.query("page_token")).collect();
    assert_eq!(
        tokens,
        [None, Some(second.to_string()), Some("page3".to_string())]
    );

    // Page order, not symbol order: the January contract came first.
    let symbols: Vec<String> = listing.items.iter().map(|s| s.symbol.to_string()).collect();
    assert_eq!(
        symbols,
        [
            "UVXY270115C00030000",
            "UVXY261218C00025000",
            "UVXY261218P00025000",
            "UVXY261218C00030000",
        ]
    );
    assert_eq!(listing.report.skipped, 1);
}

#[tokio::test(start_paused = true)]
async fn m1_02_contract_pages_are_followed_too() {
    let server = MockServer::new();
    let mut last: serde_json::Value = serde_json::from_str(CONTRACTS).unwrap();
    last["next_page_token"] = serde_json::Value::Null;
    server.script(CONTRACTS_PATH, [ok(CONTRACTS), ok(last.to_string())]);

    let listing = client(&server)
        .option_contracts(&uvxy(), date(2026, 11, 27), date(2027, 1, 15))
        .await
        .unwrap();

    let received = server.received();
    assert_eq!(received.len(), 2);
    assert_eq!(received[1].query("page_token").as_deref(), Some("MTAw"));
    assert_eq!(listing.items.len(), 6);
    assert_eq!(listing.report.skipped, 2);
}

#[tokio::test(start_paused = true)]
async fn m1_02_a_page_token_that_repeats_stops_with_an_error() {
    let server = MockServer::new();
    server.script(
        CHAIN_PATH,
        [
            ok(snapshots_page(&["UVXY261218C00025000"], Some("again"))),
            ok(snapshots_page(&["UVXY261218P00025000"], Some("again"))),
        ],
    );

    let result = client(&server).option_chain(&uvxy()).await;

    assert_eq!(
        result,
        Err(RestError::PageLoop {
            token: "again".to_string()
        })
    );
    assert_eq!(server.received().len(), 2);
}

// Check 2

#[tokio::test(start_paused = true)]
async fn m1_02_both_auth_headers_are_on_every_request() {
    let server = MockServer::new();
    server.script(
        CHAIN_PATH,
        [
            ok(snapshots_page(&["UVXY261218C00025000"], Some("two"))),
            status(503, "unavailable"),
            ok(snapshots_page(&["UVXY261218P00025000"], None)),
        ],
    );
    server.script(ACCOUNT_PATH, [Reply::Drop, ok(ACCOUNT)]);
    server.script(
        CONTRACTS_PATH,
        [status(401, r#"{"message":"unauthorized."}"#)],
    );
    let client = client(&server);

    client.option_chain(&uvxy()).await.unwrap();
    client.account().await.unwrap();
    let refused = client
        .option_contracts(&uvxy(), date(2026, 11, 27), date(2027, 1, 15))
        .await;
    assert_eq!(refused, Err(RestError::Unauthorized { status: 401 }));

    let received = server.received();
    assert_eq!(received.len(), 6);
    for r in &received {
        assert_eq!(
            r.request.header("APCA-API-KEY-ID"),
            Some(KEY_ID),
            "{}",
            r.path()
        );
        assert_eq!(
            r.request.header("APCA-API-SECRET-KEY"),
            Some(SECRET_KEY),
            "{}",
            r.path()
        );
        assert!(
            r.request.headers.iter().all(|h| h.sensitive),
            "{}",
            r.path()
        );
    }
}

// Check 3

#[tokio::test(start_paused = true)]
async fn m1_02_429_then_200_is_one_retry_after_the_backoff() {
    let server = MockServer::new();
    server.script(
        ACCOUNT_PATH,
        [
            status(429, r#"{"message":"too many requests."}"#),
            ok(ACCOUNT),
        ],
    );

    let account = client(&server).account().await;

    assert!(account.is_ok(), "{account:?}");
    let received = server.received();
    assert_eq!(seconds(&received), [0.0, 1.0]);
}

#[tokio::test(start_paused = true)]
async fn m1_02_five_500s_give_upstream_and_no_sixth_request() {
    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [status(500, "internal error")]);

    let result = client(&server).account().await;

    assert_eq!(
        result,
        Err(RestError::Upstream {
            status: 500,
            attempts: 5
        })
    );
    // Waits of 1, 2, 4 and 8 seconds between the five attempts.
    assert_eq!(seconds(&server.received()), [0.0, 1.0, 3.0, 7.0, 15.0]);

    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(server.received().len(), 5);
}

#[tokio::test(start_paused = true)]
async fn m1_02_no_response_is_retried_like_a_500() {
    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [Reply::Drop, Reply::Drop, ok(ACCOUNT)]);
    assert!(client(&server).account().await.is_ok());
    assert_eq!(seconds(&server.received()), [0.0, 1.0, 3.0]);

    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [Reply::Drop]);
    let result = client(&server).account().await;
    assert_eq!(
        result,
        Err(RestError::Transport {
            message: "connection reset by peer".to_string(),
            attempts: 5
        })
    );
    assert_eq!(server.received().len(), 5);
}

#[tokio::test(start_paused = true)]
async fn m1_02_other_4xx_are_not_retried() {
    for (code, body, expected) in [
        (401, "{}", RestError::Unauthorized { status: 401 }),
        (403, "{}", RestError::Unauthorized { status: 403 }),
        (
            422,
            r#"{"code":42210000,"message":"invalid expiration_date"}"#,
            RestError::Rejected {
                status: 422,
                message: "invalid expiration_date".to_string(),
            },
        ),
        (
            404,
            "not json",
            RestError::Rejected {
                status: 404,
                message: "not json".to_string(),
            },
        ),
    ] {
        let server = MockServer::new();
        server.script(ACCOUNT_PATH, [status(code, body)]);
        assert_eq!(client(&server).account().await, Err(expected), "{code}");
        assert_eq!(server.received().len(), 1, "{code}");
    }
}

#[tokio::test(start_paused = true)]
async fn m1_02_a_page_that_does_not_map_is_a_mapping_error_and_not_retried() {
    let server = MockServer::new();
    server.script(CHAIN_PATH, [ok(r#"{"next_page_token": null}"#)]);
    let result = client(&server).option_chain(&uvxy()).await;
    assert!(
        matches!(&result, Err(RestError::Mapping(e)) if e.field == "snapshots"),
        "{result:?}"
    );
    assert_eq!(server.received().len(), 1);
}

// Check 4

#[tokio::test(start_paused = true)]
async fn m1_02_limiter_at_200_per_minute_runs_250_calls_as_200_then_50() {
    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [ok(ACCOUNT)]);
    let client = Arc::new(client(&server));
    let start = tokio::time::Instant::now();

    let mut calls = JoinSet::new();
    for _ in 0..250 {
        let client = Arc::clone(&client);
        calls.spawn(async move {
            client.account().await.unwrap();
            start.elapsed()
        });
    }
    let finished: Vec<Duration> = calls.join_all().await;

    let minute = Duration::from_secs(60);
    let first = finished.iter().filter(|t| **t < minute).count();
    let second = finished
        .iter()
        .filter(|t| (minute..2 * minute).contains(t))
        .count();
    assert_eq!((first, second), (200, 50));

    // The server saw the same: 200 requests at t = 0 and 50 at t = 60 s.
    let mut at = seconds(&server.received());
    at.dedup();
    assert_eq!(at, [0.0, 60.0]);
}

#[tokio::test(start_paused = true)]
async fn m1_02_the_window_slides_rather_than_resetting() {
    let limiter = RateLimiter::per_minute(3.try_into().unwrap());
    let start = tokio::time::Instant::now();
    let mut grants = Vec::new();
    for pause in [0, 10, 10, 0, 0, 0] {
        tokio::time::sleep(Duration::from_secs(pause)).await;
        limiter.acquire().await;
        grants.push(start.elapsed().as_secs());
    }
    // Grants at 0, 10 and 20 s; each later one waits for the grant three
    // back to be a minute old.
    assert_eq!(grants, [0, 10, 20, 60, 70, 80]);
}

#[tokio::test(start_paused = true)]
async fn m1_02_data_and_trading_hosts_are_limited_separately() {
    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [ok(ACCOUNT)]);
    server.script(CHAIN_PATH, [ok(EDGE_CASES)]);
    let client = client(&server);

    for _ in 0..200 {
        client.account().await.unwrap();
    }
    client.option_chain(&uvxy()).await.unwrap();

    let chain = server
        .received()
        .into_iter()
        .find(|r| r.path() == CHAIN_PATH);
    assert_eq!(chain.unwrap().at, Duration::ZERO);
}

// Check 6

#[tokio::test(start_paused = true)]
async fn m1_02_chain_request_carries_feed_opra_and_limit_1000() {
    let server = MockServer::new();
    server.script(
        CHAIN_PATH,
        [
            ok(snapshots_page(&["UVXY261218C00025000"], Some("two"))),
            ok(snapshots_page(&["UVXY261218P00025000"], None)),
        ],
    );

    client(&server).option_chain(&uvxy()).await.unwrap();

    let received = server.received();
    assert_eq!(received.len(), 2);
    for r in &received {
        assert_eq!(r.request.url.host_str(), Some("data.mock"));
        assert_eq!(r.query("feed").as_deref(), Some("opra"));
        assert_eq!(r.query("limit").as_deref(), Some("1000"));
    }
}

#[tokio::test(start_paused = true)]
async fn m1_02_contracts_request_asks_for_deliverables_and_the_expiry_range() {
    let server = MockServer::new();
    server.script(
        CONTRACTS_PATH,
        [ok(r#"{"option_contracts": [], "next_page_token": null}"#)],
    );

    let listing = client(&server)
        .option_contracts(&uvxy(), date(2026, 11, 27), date(2027, 1, 15))
        .await
        .unwrap();

    assert!(listing.items.is_empty());
    let r = &server.received()[0];
    assert_eq!(r.request.url.host_str(), Some("trading.mock"));
    for (name, value) in [
        ("underlying_symbols", "UVXY"),
        ("show_deliverables", "true"),
        ("expiration_date_gte", "2026-11-27"),
        ("expiration_date_lte", "2027-01-15"),
        ("limit", "10000"),
    ] {
        assert_eq!(r.query(name).as_deref(), Some(value), "{name}");
    }
}

// The real transport, on a loopback socket and the real clock.

#[tokio::test]
async fn m1_02_reqwest_transport_puts_headers_and_query_on_the_wire() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        let mut buffer = [0u8; 1024];
        while !head.ends_with(b"\r\n\r\n") {
            let n = socket.read(&mut buffer).await.unwrap();
            assert!(n > 0, "client closed before the request head ended");
            head.extend_from_slice(&buffer[..n]);
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{EDGE_CASES}",
            EDGE_CASES.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
        String::from_utf8(head).unwrap()
    });

    let base = Url::parse(&format!("http://{address}")).unwrap();
    let transport = ReqwestTransport::new(Duration::from_secs(10)).unwrap();
    let client = RestClient::new(
        transport,
        Credentials::new(KEY_ID, SECRET_KEY),
        RestConfig::new(base.clone(), base),
    );
    let listing = client.option_chain(&uvxy()).await.unwrap();
    assert_eq!(listing.items.len(), 3);

    let head = server.await.unwrap();
    let mut lines = head.lines();
    assert_eq!(
        lines.next(),
        Some("GET /v1beta1/options/snapshots/UVXY?feed=opra&limit=1000 HTTP/1.1")
    );
    let header = |name: &str| {
        head.lines().skip(1).find_map(|line| {
            let (n, v) = line.split_once(':')?;
            n.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    };
    assert_eq!(header("APCA-API-KEY-ID").as_deref(), Some(KEY_ID));
    assert_eq!(header("APCA-API-SECRET-KEY").as_deref(), Some(SECRET_KEY));
}
