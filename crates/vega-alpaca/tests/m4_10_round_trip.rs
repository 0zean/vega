//! Plan unit M4-10: the paper round trip, run by the account owner with
//! `cargo run -p vega-desktop --example round_trip -- --submit`. Check
//! numbers refer to docs/PLAN.md.
//!
//! The checks read what the run saves to `fixtures/alpaca/recorded/`, so
//! they are ignored until it has run; then they confirm or correct, against
//! Alpaca's real payloads, the order body M4-03 writes and the trade-stream
//! fields M4-04 reads.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;
use vega_alpaca::record::{self, REDACTED};
use vega_alpaca::trade_stream::order_update;
use vega_domain::TradeEvent;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/alpaca")
}

fn read(name: &str) -> Value {
    let path = fixtures().join("recorded").join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; run the M4-10 probe first", path.display()));
    assert_eq!(record::scan(&text).unwrap(), vec![], "{name}");
    serde_json::from_str(&text).unwrap()
}

fn keys(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

// Check 1

#[test]
#[ignore = "needs the M4-10 round trip, run by the account owner"]
fn m4_10_the_order_reached_new_and_then_canceled() {
    let summary = read("round_trip_summary.json");
    assert_eq!(summary["verdict"], "accepted", "{summary}");
    let events: Vec<&str> = summary["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    let new = events
        .iter()
        .position(|e| *e == "new")
        .expect("a `new` event");
    let canceled = events
        .iter()
        .position(|e| *e == "canceled")
        .expect("a `canceled` event");
    assert!(new < canceled, "{events:?}");
    assert_eq!(events.last(), Some(&"canceled"), "{events:?}");
}

// Check 2

#[test]
#[ignore = "needs the M4-10 round trip, run by the account owner"]
fn m4_10_recorded_payloads_confirm_the_field_names() {
    // The body sent has M4-03's fields, top level and per leg, as the
    // hand-written golden does.
    let golden: Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures().join("order_f4.json")).unwrap())
            .unwrap();
    let sent = read("round_trip_request.json");
    assert_eq!(keys(&sent), keys(&golden), "top-level fields");
    assert_eq!(sent["order_class"], "mleg");
    assert_eq!(sent["client_order_id"], REDACTED);
    let legs = sent["legs"].as_array().unwrap();
    assert_eq!(legs.len(), 2);
    for leg in legs {
        assert_eq!(keys(leg), keys(&golden["legs"][0]), "leg fields");
    }

    // Alpaca's replies carry what the gateway reads: `id`,
    // `client_order_id` and `status` on the order.
    let calls = read("round_trip_replies.json");
    let calls = calls.as_array().unwrap();
    let post = calls
        .iter()
        .find(|c| c["method"] == "POST")
        .expect("the submission");
    assert_eq!(post["path"], "/v2/orders");
    assert_eq!(post["http_status"], 200);
    for field in ["id", "client_order_id", "status"] {
        assert!(post["reply"].get(field).is_some(), "reply lacks `{field}`");
    }
    assert!(calls.iter().any(|c| c["method"] == "DELETE"), "the cancel");

    // Every trade update parses with M4-04's mapping, and the events seen
    // are ones it names.
    let frames = read("round_trip_events.json");
    let updates: Vec<&Value> = frames
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["stream"] == "trade_updates")
        .collect();
    assert!(!updates.is_empty(), "no trade updates were recorded");
    for frame in updates {
        let update =
            order_update(&frame["data"]).unwrap_or_else(|| panic!("M4-04 cannot read {frame}"));
        if let TradeEvent::Other { name } = &update.event {
            assert!(
                ["pending_cancel", "pending_new"].contains(&name.as_str()),
                "an event M4-04 does not name: {name}"
            );
        }
    }
    assert!(
        frames
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["stream"] == "authorization" && f["data"]["status"] == "authorized"),
        "the authorization reply M4-04 waits for"
    );
}

// Check 3

#[test]
#[ignore = "needs the M4-10 round trip, run by the account owner"]
fn m4_10_the_buying_power_estimate_and_the_actual_change_are_recorded() {
    let summary = read("round_trip_summary.json");
    let estimate = summary["ticket"]["buying_power_estimate"].as_str();
    assert!(estimate.is_some(), "the ticket's estimate: {summary}");
    for field in ["options_buying_power_before", "options_buying_power_after"] {
        assert!(summary[field].is_string(), "{field}: {summary}");
    }
    // The change log carries both, for the account owner's run.
    let plan =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/PLAN.md"))
            .unwrap();
    let line = plan
        .lines()
        .find(|l| l.starts_with("| 20") && l.contains("| M4-10 |"))
        .expect("a change-log line for M4-10");
    assert!(line.contains(estimate.unwrap()), "the estimate is logged");
    let change = summary["options_buying_power_change"].as_str().unwrap();
    assert!(line.contains(change), "the account's change is logged");
}
