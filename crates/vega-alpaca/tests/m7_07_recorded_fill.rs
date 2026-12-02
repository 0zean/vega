//! Plan unit M7-07: what Alpaca sent when orders filled, as the account
//! owner's run of `cargo run -p vega-alpaca --example paper_fill --
//! --submit` recorded it on 2026-12-02. Check numbers refer to
//! docs/PLAN.md. The run bought one UVXY Dec 11 18.5 call, bought the
//! 18.5/19 call spread, rested and cancelled a short 19.5 call against the
//! long held, and sold everything in one 2:1 order.

use std::path::Path;
use std::str::FromStr;

use serde_json::Value;
use vega_alpaca::gateway::order_report;
use vega_alpaca::mapping;
use vega_alpaca::trade_stream::order_update;
use vega_app::ports::HeldInstrument;
use vega_domain::{Decimal, OrderState, OrderTracker, OrderUpdate, Price, TradeEvent};

fn recorded(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/alpaca/recorded")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

/// The `data` of every `trade_updates` message, in the order received.
fn trade_updates() -> Vec<Value> {
    recorded("paper_fill_events.json")
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["stream"] == "trade_updates")
        .map(|m| m["data"].clone())
        .collect()
}

fn updates() -> Vec<OrderUpdate> {
    trade_updates()
        .iter()
        .map(|data| order_update(data).unwrap_or_else(|| panic!("{} did not map", data["event"])))
        .collect()
}

fn fills() -> Vec<(String, vega_domain::Execution)> {
    updates()
        .into_iter()
        .filter_map(|u| match u.event {
            TradeEvent::Fill { execution } => Some((u.broker_id, execution)),
            _ => None,
        })
        .collect()
}

/// The reply to the call in `step` matching `method` and, if given, whose
/// path ends with `tail`; the last such call.
fn reply(step: &str, method: &str, path_starts: &str) -> Value {
    recorded("paper_fill_calls.json")
        .as_array()
        .unwrap()
        .iter()
        .rfind(|c| {
            c["step"] == step
                && c["method"] == method
                && c["path"].as_str().unwrap().starts_with(path_starts)
        })
        .unwrap_or_else(|| panic!("no {method} {path_starts} in {step}"))["reply"]
        .clone()
}

// Check 1

#[test]
fn m7_07_every_recorded_trade_update_maps() {
    // Twelve updates: none is skipped as malformed, which before this probe
    // both multi-leg fills were.
    assert_eq!(updates().len(), 12);
    assert_eq!(fills().len(), 3);
}

#[test]
fn m7_07_a_single_leg_fill_names_its_execution_in_contracts_at_the_price_paid() {
    let data = &trade_updates()[2];
    assert_eq!(data["event"], "fill");
    assert_eq!(data["order"]["order_class"], "simple");
    for field in ["execution_id", "qty", "price", "timestamp", "position_qty"] {
        assert!(data[field].is_string(), "{field}: {}", data[field]);
    }
    let (order, execution) = &fills()[0];
    assert_eq!(order, "id-1");
    assert_eq!(execution.id, "exec-2");
    assert_eq!((execution.qty, execution.price), (dec("1"), dec("1.07")));
    assert_eq!(
        execution.at.to_rfc3339(),
        "2026-12-02T18:55:59.544413611+00:00"
    );
}

#[test]
fn m7_07_a_multi_leg_fill_is_one_update_in_the_orders_units_at_its_net_price() {
    let all = trade_updates();
    let spread = all
        .iter()
        .find(|d| d["event"] == "fill" && d["order"]["id"] == "id-2")
        .unwrap();
    // One update for the order, not one per leg: no update names a leg's
    // order (id-3, id-4) as its own.
    assert!(all.iter().all(|d| {
        !["id-3", "id-4", "id-10", "id-11"].contains(&d["order"]["id"].as_str().unwrap())
    }));
    // It names no execution of its own; each leg has one, with its own
    // price and its own count of contracts.
    assert!(spread.get("execution_id").is_none());
    let legs = spread["legs"].as_array().unwrap();
    let leg = |i: usize| {
        (
            legs[i]["symbol"].as_str().unwrap(),
            legs[i]["qty"].as_str().unwrap(),
            legs[i]["price"].as_str().unwrap(),
            legs[i]["execution_id"].as_str().unwrap(),
        )
    };
    assert_eq!(leg(0), ("UVXY261211C00018500", "1", "1.07", "exec-3"));
    assert_eq!(leg(1), ("UVXY261211C00019000", "1", "0.8", "exec-4"));
    // The order's own figures: one unit, at the net debit 1.07 − 0.80.
    assert_eq!(
        (&spread["qty"], &spread["price"]),
        (&"1".into(), &"0.27".into())
    );

    let (order, execution) = &fills()[1];
    assert_eq!(order, "id-2");
    assert_eq!(execution.id, "exec-3+exec-4");
    assert_eq!((execution.qty, execution.price), (dec("1"), dec("0.27")));
}

#[test]
fn m7_07_a_two_to_one_fill_counts_units_of_the_order_and_its_legs_count_contracts() {
    let all = trade_updates();
    let close = all
        .iter()
        .find(|d| d["event"] == "fill" && d["order"]["id"] == "id-9")
        .unwrap();
    // One unit of the order is two of the long and one of the short.
    assert_eq!(close["qty"], "1");
    let legs = close["legs"].as_array().unwrap();
    assert_eq!(
        (&legs[0]["qty"], &legs[1]["qty"]),
        (&"2".into(), &"1".into())
    );
    let ratios: Vec<&str> = close["order"]["legs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["ratio_qty"].as_str().unwrap())
        .collect();
    assert_eq!(ratios, ["2", "1"]);
    // Net per unit, a credit: 0.92 paid − 2 × 0.90 received.
    assert_eq!(close["price"], "-0.88");
    assert_eq!(dec("0.92") - dec("2") * dec("0.9"), dec("-0.88"));

    let (order, execution) = &fills()[2];
    assert_eq!(order, "id-9");
    assert_eq!(execution.id, "exec-7+exec-8");
    assert_eq!((execution.qty, execution.price), (dec("1"), dec("-0.88")));
    // So the journal's lots, ratio × units per leg, are the contracts
    // that traded: 2 and 1.
    assert_eq!(
        dec("2") * execution.qty,
        dec(legs[0]["qty"].as_str().unwrap())
    );
}

#[test]
fn m7_07_the_tracker_ends_with_three_orders_filled_and_the_cover_test_cancelled() {
    let mut tracker = OrderTracker::new();
    for update in updates() {
        tracker.apply(&update);
    }
    for order in ["id-1", "id-2", "id-9"] {
        let tracked = tracker.get(order).unwrap();
        assert_eq!(tracked.state, OrderState::Filled, "{order}");
        assert_eq!(tracked.filled(), dec("1"), "{order}");
    }
    assert_eq!(tracker.get("id-5").unwrap().state, OrderState::Canceled);
    // Replayed, as after a reconnect, nothing is counted twice.
    for update in updates() {
        tracker.apply(&update);
    }
    assert_eq!(tracker.get("id-2").unwrap().filled(), dec("1"));
}

#[test]
fn m7_07_the_orders_read_back_agree_with_the_stream() {
    let spread = order_report(&reply("spread", "GET", "/v2/orders/")).unwrap();
    assert_eq!(spread.state, OrderState::Filled);
    assert_eq!(
        (spread.filled, spread.average_price),
        (dec("1"), Some(dec("0.27")))
    );
    assert!(spread.filled_at.is_some());
    // A credit reads as a negative average price.
    let close = order_report(&reply("close", "GET", "/v2/orders/")).unwrap();
    assert_eq!(
        (close.filled, close.average_price),
        (dec("1"), Some(dec("-0.88")))
    );
    let cover = order_report(&reply("cover", "GET", "/v2/orders/")).unwrap();
    assert_eq!(
        (cover.state, cover.filled),
        (OrderState::Canceled, dec("0"))
    );
    // Just placed, an order is `pending_new`: open, nothing filled.
    let placed = order_report(&reply("single", "POST", "/v2/orders")).unwrap();
    assert_eq!(
        (placed.state, placed.filled),
        (OrderState::Working, dec("0"))
    );
}

// Check 2

#[test]
fn m7_07_the_recorded_positions_map_as_m7_01_reads_them() {
    let held = mapping::positions(&reply("held", "GET", "/v2/positions").to_string()).unwrap();
    let legs: Vec<(String, i64, Price)> = held
        .into_iter()
        .map(|leg| {
            let HeldInstrument::Option(symbol) = leg.instrument else {
                panic!("the probe held options only");
            };
            (symbol.to_string(), leg.quantity, leg.average_entry)
        })
        .collect();
    // Two of the long (one bought alone, one in the spread) and the short.
    // Alpaca writes a short's quantity with its sign, and its side too.
    assert_eq!(
        legs,
        [
            (
                "UVXY261211C00018500".to_string(),
                2,
                Price::parse("1.07").unwrap()
            ),
            (
                "UVXY261211C00019000".to_string(),
                -1,
                Price::parse("0.8").unwrap()
            ),
        ]
    );
    let after = mapping::positions(&reply("after", "GET", "/v2/positions").to_string()).unwrap();
    assert_eq!(after, []);
}

#[test]
fn m7_07_fill_activities_are_per_leg_with_the_legs_own_order_and_price() {
    let fills = reply("after", "GET", "/v2/account/activities/FILL");
    let fills = fills.as_array().unwrap();
    // One for the single call, and one for each leg of the two orders.
    assert_eq!(fills.len(), 5);
    let seen: Vec<(&str, &str, &str, &str, &str)> = fills
        .iter()
        .map(|f| {
            let text = |name: &str| f[name].as_str().unwrap();
            (
                text("order_id"),
                text("symbol"),
                text("side"),
                text("qty"),
                text("price"),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("id-10", "UVXY261211C00018500", "sell", "2", "0.9"),
            ("id-11", "UVXY261211C00019000", "buy", "1", "0.92"),
            ("id-4", "UVXY261211C00019000", "sell_short", "1", "0.8"),
            ("id-3", "UVXY261211C00018500", "buy", "1", "1.07"),
            ("id-1", "UVXY261211C00018500", "buy", "1", "1.07"),
        ]
    );
    // A leg's activity names the leg's order, never the order Vega sent:
    // id-2 and id-9 appear in none.
    assert!(seen.iter().all(|f| f.0 != "id-2" && f.0 != "id-9"));
}

// Check 3

#[test]
fn m7_07_alpaca_took_a_short_call_against_a_long_already_held() {
    let summary = recorded("paper_fill_summary.json");
    // "cancelled" is the probe's word for taken, rested, and cancelled by
    // the probe; a refusal would read "rejected".
    assert_eq!(summary["cover"], "cancelled");
    let taken = reply("cover", "POST", "/v2/orders");
    assert_eq!(taken["symbol"], "UVXY261211C00019500");
    assert_eq!(
        (&taken["side"], &taken["position_intent"]),
        (&"sell".into(), &"sell_to_open".into())
    );
    // What it had to count: the account held two of the 18.5 calls and was
    // short one 19 call, so one long was free.
    let last = trade_updates()
        .into_iter()
        .rfind(|d| d["event"] == "fill" && d["order"]["id"] == "id-2")
        .unwrap();
    assert_eq!(last["position_qtys"]["UVXY261211C00018500"], "2");
    assert_eq!(last["position_qtys"]["UVXY261211C00019000"], "-1");
}

#[test]
fn m7_07_a_dotted_underlyings_options_trade_under_a_root_without_the_dot() {
    let contracts = reply("dotted", "GET", "/v2/options/contracts");
    let first = &contracts["option_contracts"][0];
    assert_eq!(first["underlying_symbol"], "BRK.B");
    assert_eq!(first["root_symbol"], "BRKB");
    assert!(first["symbol"].as_str().unwrap().starts_with("BRKB"));
}

// The recordings themselves.

#[test]
fn m7_07_the_recorded_calls_name_no_order_in_their_paths() {
    let calls = recorded("paper_fill_calls.json");
    for call in calls.as_array().unwrap() {
        let path = call["path"].as_str().unwrap();
        if let Some(id) = path.strip_prefix("/v2/orders/") {
            let id = id.split('?').next().unwrap();
            assert!(id.starts_with("id-"), "{path}");
        }
    }
}
