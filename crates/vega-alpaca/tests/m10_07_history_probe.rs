//! Plan unit M10-07, the part that needs no network: the probe that records
//! Alpaca's daily bars, corporate actions and asset record, run here against
//! an in-memory server and made-up payloads. The account owner runs the
//! real thing with `cargo run -p vega-alpaca --example record_history`.
//!
//! The plan's two checks rest on what that run records. These tests cover
//! the probe itself: what it asks, what it saves, what it refuses to save,
//! and how it tells split-adjusted bars from bars as traded.

mod support;

use std::str::FromStr;

use serde_json::{Value, json};
use support::*;
use vega_alpaca::history_probe::{
    CUSIP_PLACEHOLDER, Comparison, DefaultAdjustment, Fetched, Pages, compare, fetch, files,
    summary,
};
use vega_alpaca::http::Method;
use vega_alpaca::mapping::corporate_action_splits;
use vega_alpaca::record::{self, Recorded, RecordingTransport, Recordings};
use vega_alpaca::{Credentials, RestClient};
use vega_domain::{Bar, Decimal, NaiveDate, Price, Split};

const PAGE_1: &str = include_str!("../../../fixtures/alpaca/bars_page_1.json");
const PAGE_2: &str = include_str!("../../../fixtures/alpaca/bars_page_2.json");
const ACTIONS: &str = include_str!("../../../fixtures/alpaca/corporate_actions.json");
const ASSET: &str = include_str!("../../../fixtures/alpaca/asset.json");

const BARS_PATH: &str = "/v2/stocks/UVXY/bars";
const ACTIONS_PATH: &str = "/v1/corporate-actions";
const ASSET_PATH: &str = "/v2/assets/UVXY";

/// The raw closes of the two hand-written pages, around the 1-for-10
/// reverse split of 2024-04-11.
const RAW: [(&str, &str); 5] = [
    ("2024-04-08", "2"),
    ("2024-04-09", "2.1"),
    ("2024-04-10", "2.05"),
    ("2024-04-11", "20.9"),
    ("2024-04-12", "21.2"),
];
/// The same days on the basis after the split.
const ADJUSTED: [(&str, &str); 5] = [
    ("2024-04-08", "20"),
    ("2024-04-09", "21"),
    ("2024-04-10", "20.5"),
    ("2024-04-11", "20.9"),
    ("2024-04-12", "21.2"),
];

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn bars(closes: &[(&str, &str)]) -> Vec<Bar> {
    closes
        .iter()
        .map(|(date, close)| {
            let close = Price::parse(close).unwrap();
            Bar::new(day(date), close, close, close, close, Decimal::from(1000)).unwrap()
        })
        .collect()
}

/// One page of bars in Alpaca's shape, with these closes.
fn bars_page(closes: &[(&str, &str)]) -> String {
    let bars: Vec<Value> = closes
        .iter()
        .map(|(date, close)| {
            let close: f64 = close.parse().unwrap();
            json!({
                "t": format!("{date}T04:00:00Z"),
                "o": close, "h": close, "l": close, "c": close,
                "v": 1000, "n": 10, "vw": close,
            })
        })
        .collect();
    json!({ "bars": bars, "symbol": "UVXY", "next_page_token": null }).to_string()
}

fn reverse_split() -> Split {
    Split::new(
        uvxy(),
        day("2024-04-11"),
        Decimal::from(10),
        Decimal::from(1),
    )
    .unwrap()
}

fn keys() -> Credentials {
    Credentials::new(KEY_ID, SECRET_KEY)
}

/// A server that answers the probe's four calls: two pages of raw bars,
/// then `unasked` for the request without an adjustment.
fn server(unasked: &str) -> MockServer {
    let server = MockServer::new();
    server.script(BARS_PATH, [ok(PAGE_1), ok(PAGE_2), ok(unasked)]);
    server.script(ACTIONS_PATH, [ok(ACTIONS)]);
    server.script(ASSET_PATH, [ok(ASSET)]);
    server
}

/// Runs the probe against `server`, keeping every response.
async fn run(server: &MockServer) -> (Fetched, Recordings) {
    let (transport, recordings) = RecordingTransport::new(server.clone());
    let client = RestClient::new(transport, keys(), config());
    let fetched = fetch(&client, &uvxy(), day("2024-04-08"), day("2024-04-12")).await;
    (fetched, recordings)
}

fn recorded(url: &str, status: u16, body: &str) -> Recorded {
    Recorded {
        method: Method::Get,
        url: url::Url::parse(url).unwrap(),
        request_body: None,
        status,
        body: body.to_string(),
    }
}

#[tokio::test(start_paused = true)]
async fn m10_07_probe_only_reads_and_asks_for_bars_with_and_without_an_adjustment() {
    let server = server(&bars_page(&ADJUSTED));
    let (fetched, _) = run(&server).await;
    assert_eq!(fetched.errors(), Vec::<String>::new());

    let received = server.received();
    assert!(
        received
            .iter()
            .all(|r| r.request.method == Method::Get && r.request.body.is_none()),
        "the probe must only read"
    );
    let paths: Vec<&str> = received.iter().map(Received::path).collect();
    assert_eq!(
        paths,
        [BARS_PATH, BARS_PATH, BARS_PATH, ACTIONS_PATH, ASSET_PATH]
    );
    // Both raw pages name the adjustment; the third request leaves it out
    // and is otherwise the same question.
    assert_eq!(received[0].query("adjustment").as_deref(), Some("raw"));
    assert_eq!(received[1].query("adjustment").as_deref(), Some("raw"));
    assert_eq!(received[1].query("page_token").as_deref(), Some("page-2"));
    assert_eq!(received[2].query("adjustment"), None);
    assert_eq!(received[2].query("page_token"), None);
    for name in ["timeframe", "start", "end", "feed", "sort", "limit"] {
        assert_eq!(received[0].query(name), received[2].query(name), "{name}");
    }
    assert_eq!(received[2].query("timeframe").as_deref(), Some("1Day"));
    // Market data from the data host, the asset from the trading host.
    assert_eq!(received[3].request.url.host_str(), Some("data.mock"));
    assert_eq!(received[4].request.url.host_str(), Some("trading.mock"));

    assert_eq!(fetched.raw.unwrap(), bars_of_pages());
    assert_eq!(fetched.unasked.unwrap().len(), 5);
    assert_eq!(fetched.splits.unwrap(), [reverse_split()]);
    let asset = fetched.asset.unwrap();
    assert!(asset.shortable && !asset.easy_to_borrow);
}

/// The bars of the two hand-written pages, as the mapper reads them.
fn bars_of_pages() -> Vec<Bar> {
    [PAGE_1, PAGE_2]
        .iter()
        .flat_map(|page| vega_alpaca::mapping::daily_bars_page(page).unwrap().items)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn m10_07_every_page_is_saved_as_sent_under_a_name_that_says_what_was_asked() {
    let unasked = bars_page(&ADJUSTED);
    let (_, recordings) = run(&server(&unasked)).await;

    let (kept, pages, problems) = files(&recordings.all(), &uvxy(), &keys());
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(
        pages,
        Pages {
            raw: 2,
            unasked: 1,
            actions: 1
        }
    );
    let expected = [
        ("history_UVXY_bars_raw_1.json", PAGE_1),
        ("history_UVXY_bars_raw_2.json", PAGE_2),
        ("history_UVXY_bars_unasked_1.json", unasked.as_str()),
        ("history_UVXY_corporate_actions_1.json", ACTIONS),
        ("history_UVXY_asset.json", ASSET),
    ];
    assert_eq!(kept.len(), expected.len());
    for ((name, body), (expected_name, expected_body)) in kept.iter().zip(expected) {
        assert_eq!(name, expected_name);
        assert_eq!(body, expected_body, "{name} is not as sent");
        // The M1-10 recorder clears `UVXY_*.json`; these must survive it.
        assert!(!name.starts_with("UVXY_"));
    }
}

#[test]
fn m10_07_failed_replies_and_other_paths_are_not_saved() {
    let recordings = [
        recorded(
            "http://data.mock/v2/stocks/UVXY/bars?adjustment=raw",
            403,
            "{}",
        ),
        recorded("http://trading.mock/v2/account", 200, "{}"),
        recorded("http://trading.mock/v2/assets/SPY", 200, ASSET),
        recorded(
            "http://data.mock/v2/stocks/UVXY/bars?adjustment=all",
            200,
            PAGE_2,
        ),
        recorded("http://trading.mock/v2/assets/UVXY", 200, ASSET),
    ];
    let (kept, pages, problems) = files(&recordings, &uvxy(), &keys());
    let names: Vec<&str> = kept.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["history_UVXY_asset.json"]);
    assert_eq!(pages, Pages::default());
    assert_eq!(problems, Vec::<String>::new());
}

#[test]
fn m10_07_a_body_holding_a_key_or_anything_shaped_like_one_is_not_saved() {
    let asset = |extra: &str| {
        let mut value: Value = serde_json::from_str(ASSET).unwrap();
        value["note"] = json!(extra);
        value.to_string()
    };
    let cases = [
        // The very keys the probe was given.
        asset(KEY_ID),
        asset(SECRET_KEY),
        // Not ours, but shaped like a key id, a secret and an account.
        asset("PKZZZZ7Q2M4V9X1Z3B5N"),
        asset("aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5bC7d"),
        asset("PA3XYZ12ABCD"),
        // Not JSON at all.
        "<html>bad gateway</html>".to_string(),
    ];
    for body in cases {
        let recordings = [recorded("http://trading.mock/v2/assets/UVXY", 200, &body)];
        let (kept, _, problems) = files(&recordings, &uvxy(), &keys());
        assert!(kept.is_empty(), "saved: {body}");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].starts_with("history_UVXY_asset.json: "));
        assert!(problems[0].ends_with("not saved") || problems[0].contains("not saved: "));
        // A problem says where, never what.
        for secret in [KEY_ID, SECRET_KEY, "PKZZZZ", "aB3dE5", "PA3XYZ"] {
            assert!(!problems[0].contains(secret), "{}", problems[0]);
        }
    }
}

#[test]
fn m10_07_a_cusip_of_digits_is_replaced_and_nothing_else_changes() {
    // A CUSIP made only of digits reads as an account number to the M1-10
    // scan, which the M1-10 tests run over every recorded file.
    let mut actions: Value = serde_json::from_str(ACTIONS).unwrap();
    let split = &mut actions["corporate_actions"]["reverse_splits"][0];
    split["old_cusip"] = json!("743471234");
    split["new_cusip"] = json!("74347Y755");
    let sent = actions.to_string();
    assert!(!record::scan(&sent).unwrap().is_empty());

    let recordings = [recorded(
        "http://data.mock/v1/corporate-actions?symbols=UVXY",
        200,
        &sent,
    )];
    let (kept, _, problems) = files(&recordings, &uvxy(), &keys());
    assert_eq!(problems, Vec::<String>::new());
    let (name, body) = &kept[0];
    assert_eq!(name, "history_UVXY_corporate_actions_1.json");
    assert_eq!(record::scan(body).unwrap(), vec![]);

    let mut expected = actions.clone();
    expected["corporate_actions"]["reverse_splits"][0]["old_cusip"] = json!(CUSIP_PLACEHOLDER);
    assert_eq!(serde_json::from_str::<Value>(body).unwrap(), expected);
    // The splits read from it are the splits that were sent.
    assert_eq!(
        corporate_action_splits(body).unwrap().items,
        corporate_action_splits(&sent).unwrap().items
    );

    // The same digits anywhere but a CUSIP stop the file being saved.
    let mut asset: Value = serde_json::from_str(ASSET).unwrap();
    asset["note"] = json!("743471234");
    let recordings = [recorded(
        "http://trading.mock/v2/assets/UVXY",
        200,
        &asset.to_string(),
    )];
    let (kept, _, problems) = files(&recordings, &uvxy(), &keys());
    assert!(kept.is_empty());
    assert_eq!(problems.len(), 1);
}

#[test]
fn m10_07_unasked_bars_are_told_apart_by_the_days_before_a_split() {
    let raw = bars(&RAW);
    let splits = [reverse_split()];
    let verdict = |unasked: &[Bar], splits: &[Split]| compare(&raw, unasked, splits);

    // Three days come before the split; the two from it say nothing.
    assert_eq!(
        verdict(&raw, &splits),
        Comparison {
            verdict: DefaultAdjustment::Raw,
            days: 3,
            as_raw: 3,
            as_adjusted: 0
        }
    );
    assert_eq!(
        verdict(&bars(&ADJUSTED), &splits),
        Comparison {
            verdict: DefaultAdjustment::SplitAdjusted,
            days: 3,
            as_raw: 0,
            as_adjusted: 3
        }
    );
    // An adjusted price rounded to the cent is still the adjusted price.
    let rounded = [("2024-04-08", "20.01"), ("2024-04-09", "20.99")];
    assert_eq!(
        verdict(&bars(&rounded), &splits).verdict,
        DefaultAdjustment::SplitAdjusted
    );
    // One day each way, or a price that is neither: no clean answer.
    let mixed = [("2024-04-08", "2"), ("2024-04-09", "21")];
    assert_eq!(
        verdict(&bars(&mixed), &splits).verdict,
        DefaultAdjustment::Mixed
    );
    let neither = [("2024-04-08", "7")];
    assert_eq!(
        verdict(&bars(&neither), &splits),
        Comparison {
            verdict: DefaultAdjustment::Mixed,
            days: 1,
            as_raw: 0,
            as_adjusted: 0
        }
    );
    // No split, a split after every bar's day has passed, or no day in
    // common before it: the days asked for cannot tell.
    assert_eq!(verdict(&raw, &[]).verdict, DefaultAdjustment::Undetermined);
    let early = Split::new(uvxy(), day("2024-04-08"), 10.into(), 1.into()).unwrap();
    assert_eq!(
        verdict(&bars(&ADJUSTED), &[early]).verdict,
        DefaultAdjustment::Undetermined
    );
    assert_eq!(
        verdict(&bars(&ADJUSTED[3..]), &splits).verdict,
        DefaultAdjustment::Undetermined
    );
}

#[test]
fn m10_07_two_splits_compound_on_the_days_before_both() {
    // 1-for-10 on the 10th, then 1-for-5 on the 12th: a price on the 9th
    // is 50 times itself on the last basis, one on the 11th 5 times.
    let raw = bars(&[
        ("2024-04-09", "1"),
        ("2024-04-11", "10"),
        ("2024-04-12", "50"),
    ]);
    let splits = [
        Split::new(uvxy(), day("2024-04-10"), 10.into(), 1.into()).unwrap(),
        Split::new(uvxy(), day("2024-04-12"), 5.into(), 1.into()).unwrap(),
    ];
    let adjusted = bars(&[
        ("2024-04-09", "50"),
        ("2024-04-11", "50"),
        ("2024-04-12", "50"),
    ]);
    assert_eq!(
        compare(&raw, &adjusted, &splits),
        Comparison {
            verdict: DefaultAdjustment::SplitAdjusted,
            days: 2,
            as_raw: 0,
            as_adjusted: 2
        }
    );
    assert_eq!(compare(&raw, &raw, &splits).verdict, DefaultAdjustment::Raw);
}

#[tokio::test(start_paused = true)]
async fn m10_07_summary_states_the_default_and_checks_the_split_against_raw_closes() {
    for (unasked, verdict) in [(ADJUSTED, "split_adjusted"), (RAW, "raw")] {
        let (fetched, recordings) = run(&server(&bars_page(&unasked))).await;
        let (_, pages, _) = files(&recordings.all(), &uvxy(), &keys());
        let summary = summary(
            &uvxy(),
            day("2024-04-08"),
            day("2024-04-12"),
            "sip",
            &fetched,
            pages,
        );
        assert_eq!(summary["bars_without_adjustment_parameter"], verdict);
        assert_eq!(summary["days_before_a_split_compared"], 3);
        assert_eq!(summary["symbol"], "UVXY");
        assert_eq!(summary["raw_bar_pages"], 2);
        assert_eq!(summary["unasked_bar_pages"], 1);
        assert_eq!(summary["corporate_action_pages"], 1);
        assert_eq!(summary["raw_bars"], 5);
        assert_eq!(summary["unasked_bars"], 5);
        assert_eq!(summary["first_bar"], "2024-04-08");
        assert_eq!(summary["last_bar"], "2024-04-12");
        // As traded, the close steps up by about the split's factor on the
        // ex-date: 20.9 over 2.05.
        assert_eq!(
            summary["splits"],
            json!([{
                "ex_date": "2024-04-11",
                "old_rate": "10",
                "new_rate": "1",
                "price_factor": "10",
                "raw_close_before": "2.05",
                "raw_close_from": "20.9",
                "raw_close_ratio": "10.1951",
            }])
        );
        assert_eq!(
            summary["asset"],
            json!({ "shortable": true, "easy_to_borrow": false })
        );
        assert_eq!(summary["errors"], json!([]));
    }
}

#[tokio::test(start_paused = true)]
async fn m10_07_a_failed_call_is_reported_and_leaves_the_verdict_out() {
    // No script for the asset or the corporate actions: both answer 404.
    let server = MockServer::new();
    server.script(BARS_PATH, [ok(PAGE_1), ok(PAGE_2), ok(bars_page(&RAW))]);
    let (fetched, recordings) = run(&server).await;
    let (kept, pages, problems) = files(&recordings.all(), &uvxy(), &keys());
    assert_eq!(kept.len(), 3);
    assert_eq!(problems, Vec::<String>::new());

    let summary = summary(
        &uvxy(),
        day("2024-04-08"),
        day("2024-04-12"),
        "sip",
        &fetched,
        pages,
    );
    assert_eq!(summary["bars_without_adjustment_parameter"], Value::Null);
    assert_eq!(summary["splits"], Value::Null);
    assert_eq!(summary["asset"], Value::Null);
    assert_eq!(summary["raw_bars"], 5);
    let errors: Vec<&str> = summary["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    assert_eq!(errors.len(), 2);
    assert!(errors[0].starts_with("corporate actions: "));
    assert!(errors[1].starts_with("asset: "));
    // Nothing the probe prints holds a key.
    let text = summary.to_string();
    assert!(!text.contains(KEY_ID) && !text.contains(SECRET_KEY));
}
