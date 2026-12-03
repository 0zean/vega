//! Plan unit M10-03, the adapter's side: what each leg of a fill traded
//! at, from what Alpaca sent when the M7-07 probe's orders filled
//! (`fixtures/alpaca/recorded/paper_fill_events.json`). The positions
//! themselves are `apps/desktop/src-tauri/tests/m10_03_positions.rs`.

use std::path::Path;
use std::str::FromStr;

use serde_json::{Value, json};
use vega_alpaca::gateway::order_report;
use vega_alpaca::trade_stream::order_update;
use vega_domain::{Decimal, Execution, LegPrice, TradeEvent};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn leg(symbol: &str, price: &str) -> LegPrice {
    LegPrice {
        symbol: symbol.into(),
        price: dec(price),
    }
}

/// The `data` of every recorded fill, in the order received.
fn fills() -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/alpaca/recorded/paper_fill_events.json");
    let recorded: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    recorded
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["stream"] == "trade_updates" && m["data"]["event"] == "fill")
        .map(|m| m["data"].clone())
        .collect()
}

fn execution(data: &Value) -> Execution {
    match order_update(data).expect("the fill maps").event {
        TradeEvent::Fill { execution } => execution,
        other => panic!("not a fill: {other:?}"),
    }
}

#[test]
fn m10_03_a_recorded_multi_leg_fill_carries_each_legs_own_price() {
    let spread = fills()
        .into_iter()
        .find(|data| data["legs"].as_array().is_some_and(|legs| legs.len() == 2))
        .expect("the probe recorded a two-leg fill");
    let execution = execution(&spread);
    // The 18.5/19 call spread: 1.07 paid, 0.80 received, 0.27 net.
    assert_eq!(execution.price, dec("0.27"));
    assert_eq!(
        execution.legs,
        [
            leg("UVXY261211C00018500", "1.07"),
            leg("UVXY261211C00019000", "0.8")
        ]
    );
    // The order in the same message says the same of its legs' averages,
    // which is what a reread goes by.
    let report = order_report(&spread["order"]).unwrap();
    assert_eq!(report.leg_prices, execution.legs);
}

#[test]
fn m10_03_a_recorded_single_leg_fill_is_priced_as_its_one_leg() {
    let single = fills()
        .into_iter()
        .find(|data| data["execution_id"].is_string())
        .expect("the probe recorded a single-leg fill");
    let execution = execution(&single);
    assert_eq!(execution.legs, [leg("UVXY261211C00018500", "1.07")]);
    assert_eq!(execution.price, dec("1.07"));
    let report = order_report(&single["order"]).unwrap();
    assert_eq!(report.leg_prices, execution.legs);
}

#[test]
fn m10_03_every_recorded_fill_prices_every_leg_of_its_order() {
    for data in fills() {
        let execution = execution(&data);
        let legs = data["order"]["legs"].as_array().map_or(1, Vec::len);
        assert_eq!(execution.legs.len(), legs, "{}", data["event_id"]);
        assert!(execution.legs.iter().all(|l| l.price > Decimal::ZERO));
    }
}

#[test]
fn m10_03_a_leg_that_does_not_say_its_price_is_left_out_and_the_fill_still_maps() {
    let mut spread = fills()
        .into_iter()
        .find(|data| data["legs"].as_array().is_some_and(|legs| legs.len() == 2))
        .unwrap();
    spread["legs"][1].as_object_mut().unwrap().remove("price");
    let execution = execution(&spread);
    assert_eq!(execution.legs, [leg("UVXY261211C00018500", "1.07")]);
    assert_eq!(execution.qty, Decimal::ONE);

    // An order that has not filled reports no leg prices; one whose legs
    // have not filled yet, none for those.
    let unfilled = json!({
        "id": "order-1", "client_order_id": "vega-1", "status": "accepted",
        "filled_qty": "0", "filled_avg_price": null, "symbol": "UVXY261211C00018500",
    });
    assert!(order_report(&unfilled).unwrap().leg_prices.is_empty());
    let part = json!({
        "id": "order-1", "client_order_id": "vega-1", "status": "partially_filled",
        "filled_qty": "1", "filled_avg_price": "0.27",
        "legs": [
            {"symbol": "UVXY261211C00018500", "filled_avg_price": "1.07"},
            {"symbol": "UVXY261211C00019000", "filled_avg_price": null},
        ],
    });
    assert_eq!(
        order_report(&part).unwrap().leg_prices,
        [leg("UVXY261211C00018500", "1.07")]
    );
}
