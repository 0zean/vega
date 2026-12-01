//! Plan unit M7-01, check 2: the account's positions. Check numbers refer to
//! docs/PLAN.md. The payload is `fixtures/alpaca/positions.json`, hand-written
//! from Alpaca's documented schema; the M7-07 probe records a real one.

mod support;

use serde_json::Value;
use support::*;
use vega_alpaca::mapping::{self, Problem};
use vega_app::ports::{AccountSource, HeldInstrument, PositionLeg};
use vega_domain::{OccSymbol, Price, Symbol};

const POSITIONS: &str = include_str!("../../../fixtures/alpaca/positions.json");
const POSITIONS_PATH: &str = "/v2/positions";

fn option(symbol: &str, quantity: i64, entry: &str) -> PositionLeg {
    PositionLeg {
        instrument: HeldInstrument::Option(OccSymbol::parse(symbol).unwrap()),
        quantity,
        average_entry: Price::parse(entry).unwrap(),
    }
}

fn altered(change: impl FnOnce(&mut Value)) -> String {
    let mut value: Value = serde_json::from_str(POSITIONS).unwrap();
    change(&mut value);
    value.to_string()
}

// Check 2

#[test]
fn m7_01_a_positions_payload_maps_to_signed_holdings_with_entry_prices() {
    let held = mapping::positions(POSITIONS).unwrap();

    assert_eq!(
        held,
        [
            option("UVXY261218C00025000", -2, "1.62"),
            option("UVXY270115C00030000", 3, "1.46"),
            PositionLeg {
                instrument: HeldInstrument::Shares(Symbol::parse("UVXY").unwrap()),
                quantity: 100,
                average_entry: Price::parse("22.905").unwrap(),
            },
        ]
    );
}

#[test]
fn m7_01_the_sign_comes_from_the_side_however_the_quantity_is_written() {
    // A short written as a positive quantity is still short.
    let unsigned = altered(|v| v[0]["qty"] = "2".into());
    assert_eq!(mapping::positions(&unsigned).unwrap()[0].quantity, -2);
    // And a long written negative is still long.
    let negative = altered(|v| v[1]["qty"] = "-3".into());
    assert_eq!(mapping::positions(&negative).unwrap()[1].quantity, 3);
}

#[test]
fn m7_01_an_account_with_no_positions_holds_nothing() {
    assert_eq!(mapping::positions("[]").unwrap(), []);
}

#[test]
fn m7_01_a_bad_position_fails_the_page_and_names_the_field() {
    let cases: [(&str, String); 5] = [
        ("[2].qty", altered(|v| v[2]["qty"] = "100.5".into())),
        ("[0].qty", altered(|v| v[0]["qty"] = "0".into())),
        ("[1].side", altered(|v| v[1]["side"] = "flat".into())),
        (
            "[2].asset_class",
            altered(|v| v[2]["asset_class"] = "crypto".into()),
        ),
        (
            "[0].symbol",
            altered(|v| v[0]["symbol"] = "UVXY261218X00025000".into()),
        ),
    ];
    for (field, payload) in cases {
        let error = mapping::positions(&payload).unwrap_err();
        assert_eq!(error.field, field);
        assert!(matches!(error.problem, Problem::Invalid(_)), "{error}");
    }
    let missing = altered(|v| {
        v[1].as_object_mut().unwrap().remove("avg_entry_price");
    });
    let error = mapping::positions(&missing).unwrap_err();
    assert_eq!(
        (error.field.as_str(), &error.problem),
        ("[1].avg_entry_price", &Problem::Missing)
    );
}

#[tokio::test(start_paused = true)]
async fn m7_01_the_rest_client_reads_positions_from_the_trading_api() {
    let server = MockServer::new();
    server.script(POSITIONS_PATH, [ok(POSITIONS)]);

    let held = AccountSource::positions(&client(&server)).await.unwrap();

    assert_eq!(held, mapping::positions(POSITIONS).unwrap());
    assert_eq!(server.received()[0].path(), "/v2/positions");
}

#[tokio::test(start_paused = true)]
async fn m7_01_a_refused_positions_call_is_a_port_error_without_the_keys() {
    let server = MockServer::new();
    server.script(POSITIONS_PATH, [status(403, r#"{"message":"forbidden."}"#)]);

    let error = AccountSource::positions(&client(&server))
        .await
        .unwrap_err();

    assert!(error.message.contains("403"), "{error}");
    assert!(!error.message.contains(KEY_ID) && !error.message.contains(SECRET_KEY));
}
