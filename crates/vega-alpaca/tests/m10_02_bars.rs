//! Plan unit M10-02, the adapter's side: daily bars and splits through the
//! `History` port. Check numbers refer to docs/PLAN.md. Checks 3 to 6 are
//! `crates/vega-app/tests/m10_02_history.rs` and
//! `apps/desktop/src-tauri/tests/m10_02_live_history.rs`.
//!
//! The bars payloads are hand-written from Alpaca's documented schema; the
//! M10-07 probe records real ones.

mod support;

use std::str::FromStr;

use support::*;
use vega_alpaca::mapping::{MappingError, Problem, daily_bars_page};
use vega_app::history::{fetch, history_start};
use vega_app::ports::History;
use vega_domain::{Decimal, NaiveDate, Price};

const PAGE_1: &str = include_str!("../../../fixtures/alpaca/bars_page_1.json");
const PAGE_2: &str = include_str!("../../../fixtures/alpaca/bars_page_2.json");
const ACTIONS: &str = include_str!("../../../fixtures/alpaca/corporate_actions.json");

const BARS_PATH: &str = "/v2/stocks/UVXY/bars";
const ACTIONS_PATH: &str = "/v1/corporate-actions";

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn price(text: &str) -> Price {
    Price::parse(text).unwrap()
}

// Check 1

#[tokio::test(start_paused = true)]
async fn m10_02_two_pages_of_bars_map_to_bars_in_date_order() {
    let server = MockServer::new();
    server.script(BARS_PATH, [ok(PAGE_1), ok(PAGE_2)]);
    let client = client(&server);

    let bars = History::daily_bars(&client, &uvxy(), day("2024-04-08"), day("2024-04-12"))
        .await
        .unwrap();

    let dates: Vec<NaiveDate> = bars.iter().map(|b| b.date).collect();
    assert_eq!(
        dates,
        [
            "2024-04-08",
            "2024-04-09",
            "2024-04-10",
            "2024-04-11",
            "2024-04-12"
        ]
        .map(day)
    );
    let closes: Vec<Price> = bars.iter().map(|b| b.close).collect();
    assert_eq!(closes, ["2", "2.1", "2.05", "20.9", "21.2"].map(price));
    // Every field of a bar, as sent.
    let first = bars[0];
    assert_eq!(
        (first.open, first.high, first.low, first.volume),
        (
            price("2.03"),
            price("2.06"),
            price("1.97"),
            Decimal::from(50_000_000)
        )
    );

    // Two requests: the second carries the first page's token. Both ask
    // for daily bars as traded, over the whole of both end days.
    let received = server.received();
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].query("page_token"), None);
    assert_eq!(received[1].query("page_token").as_deref(), Some("page-2"));
    for request in &received {
        assert_eq!(request.path(), BARS_PATH);
        assert_eq!(request.request.url.host_str(), Some("data.mock"));
        assert_eq!(request.query("timeframe").as_deref(), Some("1Day"));
        assert_eq!(request.query("adjustment").as_deref(), Some("raw"));
        assert_eq!(request.query("sort").as_deref(), Some("asc"));
        assert_eq!(
            request.query("start").as_deref(),
            Some("2024-04-08T00:00:00Z")
        );
        assert_eq!(
            request.query("end").as_deref(),
            Some("2024-04-12T23:59:59Z")
        );
        assert_eq!(request.query("feed").as_deref(), Some("sip"));
    }
}

#[tokio::test(start_paused = true)]
async fn m10_02_pages_sent_out_of_order_still_come_back_in_date_order() {
    let server = MockServer::new();
    let later_first = PAGE_2.replace("\"next_page_token\": null", "\"next_page_token\": \"p2\"");
    let earlier_last = PAGE_1.replace(
        "\"next_page_token\": \"page-2\"",
        "\"next_page_token\": null",
    );
    server.script(BARS_PATH, [ok(later_first), ok(earlier_last)]);
    let bars = client(&server)
        .daily_bars(&uvxy(), day("2024-04-08"), day("2024-04-12"))
        .await
        .unwrap();
    assert!(bars.windows(2).all(|p| p[0].date < p[1].date));
    assert_eq!(bars.len(), 5);
}

#[test]
fn m10_02_a_bars_day_is_its_new_york_date_summer_and_winter() {
    // Midnight in New York is 04:00 UTC in summer and 05:00 in winter.
    let page = daily_bars_page(
        r#"{"bars": [
            {"t": "2024-01-02T05:00:00Z", "o": 8.1, "h": 8.4, "l": 8.0, "c": 8.2, "v": 100},
            {"t": "2024-07-01T04:00:00Z", "o": 25.0, "h": 25.5, "l": 24.5, "c": 25.1, "v": 200.5}
        ], "next_page_token": null, "symbol": "UVXY"}"#,
    )
    .unwrap();
    let dates: Vec<NaiveDate> = page.items.iter().map(|b| b.date).collect();
    assert_eq!(dates, [day("2024-01-02"), day("2024-07-01")]);
    assert_eq!(page.items[1].volume, Decimal::from_str("200.5").unwrap());
    assert_eq!(page.next_page_token, None);
}

#[test]
fn m10_02_no_bars_is_an_empty_page_and_a_bad_bar_names_its_field() {
    // Alpaca sends null, not an empty list, for a range with no bars.
    for empty in [
        r#"{"bars": null, "next_page_token": null, "symbol": "UVXY"}"#,
        r#"{"bars": [], "next_page_token": null, "symbol": "UVXY"}"#,
    ] {
        assert!(daily_bars_page(empty).unwrap().items.is_empty());
    }

    let no_close = PAGE_2.replacen("\"c\": 21.2,", "", 1);
    assert_eq!(
        daily_bars_page(&no_close),
        Err(MappingError {
            field: "bars[1].c".into(),
            problem: Problem::Missing,
        })
    );
    // A high below the low is not a bar.
    let upside_down = PAGE_2.replacen("\"h\": 21.35,", "\"h\": 20.0,", 1);
    let refused = daily_bars_page(&upside_down).unwrap_err();
    assert_eq!(refused.field, "bars[0]");
    assert!(matches!(refused.problem, Problem::Invalid(_)), "{refused}");
    let bad_time = PAGE_2.replacen("2024-04-11T04:00:00Z", "11 April", 1);
    assert_eq!(daily_bars_page(&bad_time).unwrap_err().field, "bars[0].t");
}

// Check 2

#[tokio::test(start_paused = true)]
async fn m10_02_a_reverse_split_payload_adjusts_earlier_closes_as_m3_04_does() {
    let server = MockServer::new();
    server.script(BARS_PATH, [ok(PAGE_1), ok(PAGE_2)]);
    server.script(ACTIONS_PATH, [ok(ACTIONS)]);
    let client = client(&server);

    // As the shell asks: the bars for a range, and every split since 2016.
    let fetched = fetch(&client, &uvxy(), day("2024-04-08"), day("2024-04-12"))
        .await
        .unwrap();

    // The payload also holds SRE's forward split and a dividend; only
    // UVXY's 1-for-10 reverse split comes back.
    assert_eq!(fetched.splits.len(), 1);
    let split = &fetched.splits[0];
    assert_eq!(split.symbol(), &uvxy());
    assert_eq!(split.ex_date(), day("2024-04-11"));
    assert_eq!(split.price_factor(), Decimal::from(10));

    // M3-04's adjustment, done by hand here (this crate may not reach
    // `vega-analytics`; `vega-app`'s M10-02 test runs the real one on the
    // same shape): every close before the ex-date times the split's
    // factor. The same closes M3-04's first check has: 2.00, 2.10 and
    // 2.05 become 20.00, 21.00 and 20.50.
    let closes: Vec<Price> = fetched
        .bars
        .iter()
        .map(|b| {
            let factor = if b.date < split.ex_date() {
                split.price_factor()
            } else {
                Decimal::ONE
            };
            Price::new(b.close.value() * factor).unwrap()
        })
        .collect();
    assert_eq!(
        closes,
        ["20.00", "21.00", "20.50", "20.90", "21.20"].map(price)
    );

    let asked: Vec<_> = server
        .received()
        .into_iter()
        .filter(|r| r.path() == ACTIONS_PATH)
        .collect();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].request.url.host_str(), Some("data.mock"));
    assert_eq!(asked[0].query("symbols").as_deref(), Some("UVXY"));
    assert_eq!(
        asked[0].query("types").as_deref(),
        Some("reverse_split,forward_split")
    );
    assert_eq!(asked[0].query("start"), Some(history_start().to_string()));
    assert_eq!(asked[0].query("end").as_deref(), Some("2024-04-12"));
}

#[tokio::test(start_paused = true)]
async fn m10_02_a_range_with_no_days_asks_for_splits_only() {
    // The cache is up to date but for today: nothing to ask of the bars.
    let server = MockServer::new();
    server.script(ACTIONS_PATH, [ok(ACTIONS)]);
    let fetched = fetch(
        &client(&server),
        &uvxy(),
        day("2024-04-13"),
        day("2024-04-12"),
    )
    .await
    .unwrap();
    assert!(fetched.bars.is_empty());
    assert_eq!(fetched.splits.len(), 1);
    assert!(server.received().iter().all(|r| r.path() == ACTIONS_PATH));
}

#[tokio::test(start_paused = true)]
async fn m10_02_a_refused_bars_request_is_a_port_error_in_alpacas_words() {
    let server = MockServer::new();
    server.script(
        BARS_PATH,
        [status(
            403,
            r#"{"message":"subscription does not permit querying recent SIP data"}"#,
        )],
    );
    let error = History::daily_bars(
        &client(&server),
        &uvxy(),
        day("2024-04-08"),
        day("2024-04-12"),
    )
    .await
    .unwrap_err();
    assert!(error.message.contains("403"), "{error}");
}
