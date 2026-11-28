//! Plan unit M1-06, checks 1 and 2: account balances. Check numbers refer
//! to docs/PLAN.md. The account payload is `fixtures/alpaca/account.json`.

mod support;

use serde_json::Value;
use support::*;
use vega_alpaca::mapping::{self, balances_of};
use vega_app::ports::{AccountSource, Balances, NOT_REPORTED};
use vega_domain::{Money, Stat};

fn money(text: &str) -> Money {
    Money::parse(text).unwrap()
}

fn balances(payload: &str) -> Balances {
    balances_of(&mapping::account(payload).unwrap())
}

fn without(field: &str) -> String {
    let mut value: Value = serde_json::from_str(ACCOUNT).unwrap();
    value.as_object_mut().unwrap().remove(field).unwrap();
    value.to_string()
}

// Check 1

#[test]
fn m1_06_equity_and_last_equity_map_to_day_pnl_exactly() {
    let b = balances(ACCOUNT);

    assert_eq!(b.net_liquidation, money("48210.55"));
    assert_eq!(b.day_pnl, money("184.25"));
    // Exactly: decimal subtraction, not a float that rounds to it.
    assert_eq!(b.day_pnl.amount().to_string(), "184.25");
    assert_eq!(b.cash, money("21310.55"));
    assert_eq!(b.buying_power, money("96421.10"));
    assert_eq!(b.options_buying_power, Stat::Value(money("18210.40")));
}

#[test]
fn m1_06_a_down_day_is_a_negative_day_pnl() {
    let mut value: Value = serde_json::from_str(ACCOUNT).unwrap();
    value["last_equity"] = "48260.60".into();
    assert_eq!(balances(&value.to_string()).day_pnl, money("-50.05"));
}

#[tokio::test(start_paused = true)]
async fn m1_06_the_rest_client_is_an_account_source() {
    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [ok(ACCOUNT)]);

    let b = client(&server).balances().await.unwrap();

    assert_eq!(b, balances(ACCOUNT));
    assert_eq!(server.received()[0].path(), "/v2/account");
}

#[tokio::test(start_paused = true)]
async fn m1_06_a_refused_account_call_is_a_port_error_without_the_keys() {
    let server = MockServer::new();
    server.script(ACCOUNT_PATH, [status(403, r#"{"message":"forbidden."}"#)]);

    let error = client(&server).balances().await.unwrap_err();

    assert!(error.message.contains("403"), "{error}");
    assert!(!error.message.contains(KEY_ID) && !error.message.contains(SECRET_KEY));
}

// Check 2

#[test]
fn m1_06_missing_options_buying_power_is_unavailable() {
    let b = balances(&without("options_buying_power"));
    assert_eq!(b.options_buying_power, Stat::unavailable(NOT_REPORTED));
    // Everything else still maps.
    assert_eq!(b.day_pnl, money("184.25"));

    let mut null: Value = serde_json::from_str(ACCOUNT).unwrap();
    null["options_buying_power"] = Value::Null;
    assert_eq!(
        balances(&null.to_string()).options_buying_power,
        Stat::unavailable(NOT_REPORTED)
    );
}
