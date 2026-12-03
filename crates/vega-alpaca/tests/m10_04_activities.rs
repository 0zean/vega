//! Plan unit M10-04, the adapter's side: the account's activities through
//! the `AccountSource` port, page after page. Check numbers refer to
//! docs/PLAN.md; the checks themselves are
//! `apps/desktop/src-tauri/tests/m10_04_activities.rs`, which this serves.
//!
//! The payloads are written from Alpaca's documented schema, as M4-06's
//! are; the M10-07 probe records real ones.

mod support;

use std::str::FromStr;

use support::*;
use vega_alpaca::rest::ACTIVITY_PAGE_LIMIT;
use vega_app::ports::AccountSource;
use vega_app::reconcile::ActivityKind;
use vega_domain::NaiveDate;

const PATH: &str = "/v2/account/activities";

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn id(n: usize) -> String {
    format!("20261218000000000::00000000-0000-0000-0000-{n:012}")
}

fn fill(n: usize) -> String {
    format!(
        r#"{{"id": "{}", "activity_type": "FILL", "transaction_time": "2026-12-18T15:00:00Z",
            "type": "fill", "price": "1.14", "qty": "1", "side": "buy",
            "symbol": "UVXY270115C00030000"}}"#,
        id(n)
    )
}

fn event(n: usize, code: &str, date: &str, symbol: &str, qty: &str) -> String {
    format!(
        r#"{{"id": "{}", "activity_type": "{code}", "date": "{date}", "net_amount": "0",
            "symbol": "{symbol}", "qty": "{qty}", "status": "executed"}}"#,
        id(n)
    )
}

fn page(entries: &[String]) -> String {
    format!("[{}]", entries.join(","))
}

/// A full page: fills, and an assignment as its last entry but one.
fn full_page() -> String {
    let mut entries: Vec<String> = (1..=ACTIVITY_PAGE_LIMIT - 2).map(fill).collect();
    entries.push(event(
        ACTIVITY_PAGE_LIMIT - 1,
        "OPASN",
        "2026-12-18",
        "UVXY261218C00025000",
        "2",
    ));
    entries.push(fill(ACTIVITY_PAGE_LIMIT));
    page(&entries)
}

#[tokio::test(start_paused = true)]
async fn m10_04_every_page_of_activities_is_read_and_only_the_option_events_kept() {
    let server = MockServer::new();
    let second = page(&[
        event(101, "OPTRD", "2026-12-18", "UVXY", "-200"),
        event(102, "OPEXP", "2026-12-18", "UVXY261218P00020000", "-1"),
    ]);
    server.script(PATH, [ok(full_page()), ok(second)]);
    let client = client(&server);

    let found = AccountSource::activities(&client, day("2026-12-01"))
        .await
        .unwrap();

    let kinds: Vec<_> = found.iter().map(|a| (a.kind, a.id.clone())).collect();
    assert_eq!(
        kinds,
        [
            (ActivityKind::Assignment, id(99)),
            (ActivityKind::ShareTrade, id(101)),
            (ActivityKind::Expiry, id(102)),
        ]
    );

    // Two requests on the trading host. The second asks from the last
    // entry of the first page, a fill; the page after it was short, so
    // there is no third.
    let received = server.received();
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].query("page_token"), None);
    assert_eq!(received[1].query("page_token"), Some(id(100)));
    for request in &received {
        assert_eq!(request.path(), PATH);
        assert_eq!(request.request.url.host_str(), Some("trading.mock"));
        // The day before the one asked from, oldest first, a hundred a page.
        assert_eq!(request.query("after").as_deref(), Some("2026-11-30"));
        assert_eq!(request.query("direction").as_deref(), Some("asc"));
        assert_eq!(request.query("page_size").as_deref(), Some("100"));
        // Every kind is asked for: no filter that a code could fail.
        assert_eq!(request.query("activity_types"), None);
    }
}

#[tokio::test(start_paused = true)]
async fn m10_04_activities_dated_before_the_day_asked_from_are_left_out() {
    let server = MockServer::new();
    // Whether `after` counts its own day is not known, so both are sent.
    let body = page(&[
        event(1, "OPEXP", "2026-11-30", "UVXY261130C00025000", "-1"),
        event(2, "OPEXP", "2026-12-01", "UVXY261201C00025000", "-1"),
    ]);
    server.script(PATH, [ok(body)]);
    let client = client(&server);

    let found = AccountSource::activities(&client, day("2026-12-01"))
        .await
        .unwrap();

    let ids: Vec<_> = found.iter().map(|a| a.id.clone()).collect();
    assert_eq!(ids, [id(2)]);
    assert_eq!(server.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn m10_04_no_activities_is_an_empty_list_and_one_request() {
    let server = MockServer::new();
    server.script(PATH, [ok("[]")]);
    let client = client(&server);

    let found = AccountSource::activities(&client, day("2026-12-01")).await;

    assert_eq!(found.unwrap(), []);
    assert_eq!(server.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn m10_04_a_full_page_that_ends_where_the_last_did_stops_with_an_error() {
    let server = MockServer::new();
    // The same full page for ever: the script repeats its last reply.
    server.script(PATH, [ok(full_page())]);
    let client = client(&server);

    let error = AccountSource::activities(&client, day("2026-12-01"))
        .await
        .unwrap_err();

    assert!(error.message.contains("came back twice"), "{error}");
    assert_eq!(server.received().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn m10_04_a_refused_activities_request_is_a_port_error_in_alpacas_words() {
    let server = MockServer::new();
    server.script(
        PATH,
        [status(
            422,
            r#"{"code": 42210000, "message": "invalid after"}"#,
        )],
    );
    let client = client(&server);

    let error = AccountSource::activities(&client, day("2026-12-01"))
        .await
        .unwrap_err();

    assert!(error.message.contains("invalid after"), "{error}");
}
