//! Plan unit M4-03: reviewed orders as Alpaca order bodies. Check numbers
//! refer to docs/PLAN.md. The golden is the hand-written
//! `fixtures/alpaca/order_f4.json`.

use std::str::FromStr;

use serde_json::Value;
use vega_alpaca::orders::{OrderMappingError, client_order_id, order_request};
use vega_domain::{
    Contract, Decimal, Deliverable, Expiry, Leg, OrderDraft, Permissions, Quantity, ReviewId,
    ReviewedOrder, Right, RiskSummary, Strategy, Strike, Symbol,
};

const F4_BODY: &str = include_str!("../../../fixtures/alpaca/order_f4.json");

const LEVEL_3: Permissions = Permissions {
    options_level: 3,
    shares_held: 0,
};

fn contract(y: i32, m: u32, d: u32, strike: &str, right: Right) -> Contract {
    Contract::standard(
        Symbol::parse("UVXY").unwrap(),
        Expiry::from_ymd(y, m, d).unwrap(),
        Strike::parse(strike).unwrap(),
        right,
    )
}

fn leg(contract: Contract, n: i32) -> Leg {
    Leg::option(contract, Quantity::new(n).unwrap())
}

fn f4() -> Strategy {
    Strategy::new([
        leg(contract(2026, 12, 18, "25", Right::Call), -2),
        leg(contract(2027, 1, 15, "30", Right::Call), 3),
    ])
    .unwrap()
}

fn reviewed(draft: OrderDraft, limit: &str, id: u128) -> ReviewedOrder {
    let risk = RiskSummary {
        max_loss: None,
        buying_power: None,
    };
    draft
        .with_limit(Decimal::from_str(limit).unwrap())
        .review(&LEVEL_3, risk, ReviewId::new(id))
        .unwrap()
}

fn body(order: &ReviewedOrder) -> Value {
    serde_json::to_value(order_request(order).unwrap()).unwrap()
}

// Check 1

#[test]
fn m4_03_f4_at_1_14_equals_the_golden_body() {
    let order = reviewed(OrderDraft::open(&f4()), "1.14", 1);
    let golden: Value = serde_json::from_str(F4_BODY).unwrap();
    assert_eq!(body(&order), golden);
}

// Check 2

#[test]
fn m4_03_a_net_credit_has_a_negative_limit() {
    // A short call vertical, entered for a 0.80 credit.
    let credit = Strategy::new([
        leg(contract(2026, 12, 18, "25", Right::Call), -1),
        leg(contract(2026, 12, 18, "30", Right::Call), 1),
    ])
    .unwrap();
    let order = reviewed(OrderDraft::open(&credit), "-0.80", 2);
    let body = body(&order);
    assert_eq!(body["limit_price"], "-0.80");
    assert_eq!(body["order_class"], "mleg");
}

// Check 3

#[test]
fn m4_03_a_closing_order_uses_the_closing_intents() {
    let order = reviewed(OrderDraft::close(&f4()), "-0.95", 3);
    let body = body(&order);
    let legs: Vec<(&str, &str, &str)> = body["legs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["symbol"].as_str().unwrap(),
                l["side"].as_str().unwrap(),
                l["position_intent"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        legs,
        [
            ("UVXY261218C00025000", "buy", "buy_to_close"),
            ("UVXY270115C00030000", "sell", "sell_to_close"),
        ]
    );
    assert_eq!(body["limit_price"], "-0.95");
}

// Check 4

#[test]
fn m4_03_one_review_maps_to_one_client_order_id() {
    let order = reviewed(OrderDraft::open(&f4()), "1.14", 41);
    let again = body(&order)["client_order_id"].clone();
    assert_eq!(body(&order)["client_order_id"], again);
    assert_eq!(body(&order.clone())["client_order_id"], again);
    assert_eq!(again, client_order_id(ReviewId::new(41)));

    // The same draft at the same limit, reviewed again, is a new order.
    let second = reviewed(OrderDraft::open(&f4()), "1.14", 42);
    assert_ne!(body(&second)["client_order_id"], again);
    // Alpaca allows at most 128 characters.
    assert!(client_order_id(ReviewId::new(u128::MAX)).len() <= 128);
}

// Beyond the numbered checks.

#[test]
fn m4_03_one_leg_is_a_simple_order_at_a_positive_price() {
    let short_put = Strategy::new([leg(contract(2026, 12, 18, "20", Right::Put), -3)]).unwrap();
    let order = reviewed(OrderDraft::open(&short_put), "-0.45", 5);
    let body = body(&order);
    assert_eq!(body.get("order_class"), None);
    assert_eq!(body.get("legs"), None);
    assert_eq!(body["symbol"], "UVXY261218P00020000");
    assert_eq!(
        (&body["side"], &body["position_intent"]),
        (&Value::from("sell"), &Value::from("sell_to_open"))
    );
    assert_eq!(
        (&body["qty"], &body["limit_price"]),
        (&"3".into(), &"0.45".into())
    );

    // A single sell at a debit makes no sense, and is refused.
    let order = reviewed(OrderDraft::open(&short_put), "0.45", 6);
    assert!(matches!(
        order_request(&order),
        Err(OrderMappingError::WrongWay { side: "sell", .. })
    ));
}

#[test]
fn m4_03_a_limit_finer_than_a_cent_is_refused() {
    let order = reviewed(OrderDraft::open(&f4()), "1.145", 7);
    assert_eq!(
        order_request(&order),
        Err(OrderMappingError::SubPenny {
            limit: Decimal::from_str("1.145").unwrap()
        })
    );
}

#[test]
fn m4_03_an_adjusted_contract_is_not_written_under_the_plain_root() {
    let adjusted = Contract {
        deliverable: Deliverable::NonStandard,
        ..contract(2026, 12, 18, "25", Right::Call)
    };
    let held = Strategy::new([leg(adjusted, 1)]).unwrap();
    // Closing a long is a sell, at a credit.
    let order = reviewed(OrderDraft::close(&held), "-1.00", 8);
    assert_eq!(
        order_request(&order),
        Err(OrderMappingError::AdjustedSymbolUnknown { leg: 0 })
    );
}
