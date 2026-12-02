//! Plan unit M7-07: the probe program the account owner runs with
//! `cargo run -p vega-alpaca --example paper_fill -- --submit`. The unit's
//! own checks are answered by that run's recordings; these check the probe
//! itself, against a broker in memory on Tokio's paused clock: what it
//! picks, what it sends, that it always sells what it bought, and that what
//! it saves names no order.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use vega_alpaca::fill_probe::{self, MAX_ASK, Outcome, Patience, Plan, Pseudonyms, Quoted};
use vega_alpaca::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};
use vega_alpaca::mapping::OptionSnapshot;
use vega_alpaca::record;
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_domain::{Decimal, Environment, NaiveDate, OccSymbol, Quote, Timestamp};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
}

fn snapshot(symbol: &str, bid: &str, ask: &str) -> OptionSnapshot {
    OptionSnapshot {
        symbol: OccSymbol::parse(symbol).unwrap(),
        quote: Quote::new(
            dec(bid),
            dec(ask),
            Timestamp::from_str("2026-12-01T15:00:00Z").unwrap(),
        )
        .unwrap(),
        implied_volatility: None,
        greeks: None,
    }
}

/// UVXY at 23.40: December 18 calls from 22 to 27, a put, and an expiry
/// three days out.
fn chain() -> Vec<OptionSnapshot> {
    vec![
        snapshot("UVXY261204C00024000", "0.40", "0.45"),
        snapshot("UVXY261218P00024000", "1.90", "2.00"),
        snapshot("UVXY261218C00027000", "0.55", "0.62"),
        snapshot("UVXY261218C00022000", "2.60", "2.75"),
        snapshot("UVXY261218C00024000", "1.50", "1.58"),
        snapshot("UVXY261218C00025000", "1.10", "1.17"),
        snapshot("UVXY261218C00026000", "0.80", "0.86"),
        snapshot("UVXY270115C00024000", "2.40", "2.55"),
    ]
}

fn planned() -> Plan {
    fill_probe::plan(&chain(), dec("23.40"), today()).unwrap()
}

// The plan.

#[test]
fn m7_07_the_probe_picks_three_consecutive_calls_above_the_price_a_week_or_more_out() {
    let plan = planned();
    let symbols = [&plan.long, &plan.short, &plan.far].map(|q| q.symbol.to_string());
    assert_eq!(
        symbols,
        [
            "UVXY261218C00024000",
            "UVXY261218C00025000",
            "UVXY261218C00026000"
        ]
    );
    assert_eq!(
        plan.long,
        Quoted {
            symbol: OccSymbol::parse("UVXY261218C00024000").unwrap(),
            bid: dec("1.50"),
            ask: dec("1.58"),
        }
    );
}

#[test]
fn m7_07_a_strike_quoted_on_one_side_moves_the_three_up() {
    let mut chain = chain();
    chain[4] = snapshot("UVXY261218C00024000", "0", "1.58");
    let plan = fill_probe::plan(&chain, dec("23.40"), today()).unwrap();
    assert_eq!(plan.long.symbol.to_string(), "UVXY261218C00025000");
    assert_eq!(plan.far.symbol.to_string(), "UVXY261218C00027000");
}

#[test]
fn m7_07_the_probe_will_not_plan_a_call_dearer_than_its_limit_or_with_nothing_to_trade() {
    assert_eq!(MAX_ASK, dec("5"));
    let mut dear = chain();
    dear[4] = snapshot("UVXY261218C00024000", "5.00", "5.01");
    let refused = fill_probe::plan(&dear, dec("23.40"), today()).unwrap_err();
    assert!(refused.contains("5.01"), "{refused}");

    // Only two strikes above the price.
    let refused = fill_probe::plan(&chain(), dec("25.50"), today()).unwrap_err();
    assert!(refused.contains("three consecutive"), "{refused}");
    assert!(fill_probe::plan(&[], dec("23.40"), today()).is_err());
}

// The orders.

#[test]
fn m7_07_the_opening_orders_are_marketable_by_a_nickel() {
    let plan = planned();
    assert_eq!(
        plan.open_single("tag-single"),
        json!({
            "symbol": "UVXY261218C00024000",
            "qty": "1",
            "side": "buy",
            "position_intent": "buy_to_open",
            "type": "limit",
            "limit_price": "1.63",
            "time_in_force": "day",
            "client_order_id": "tag-single",
        })
    );
    // Natural debit 1.58 − 1.10 = 0.48.
    assert_eq!(
        plan.open_spread("tag-spread"),
        json!({
            "order_class": "mleg",
            "qty": "1",
            "type": "limit",
            "limit_price": "0.53",
            "time_in_force": "day",
            "client_order_id": "tag-spread",
            "legs": [
                { "symbol": "UVXY261218C00024000", "ratio_qty": "1", "side": "buy",
                  "position_intent": "buy_to_open" },
                { "symbol": "UVXY261218C00025000", "ratio_qty": "1", "side": "sell",
                  "position_intent": "sell_to_open" },
            ],
        })
    );
}

#[test]
fn m7_07_the_cover_test_rests_far_above_the_market() {
    let order = planned().cover_test("tag-cover");
    assert_eq!(order["symbol"], "UVXY261218C00026000");
    assert_eq!(order["side"], "sell");
    assert_eq!(order["position_intent"], "sell_to_open");
    // Three times the 0.86 ask.
    assert_eq!(order["limit_price"], "2.58");
}

#[test]
fn m7_07_the_closing_order_sells_two_of_the_long_against_one_of_the_short() {
    let plan = planned();
    // Natural: buy back at 1.17, sell two at 1.50: a 1.83 credit. Fifteen
    // cents worse over the three contracts.
    assert_eq!(
        plan.close(2, 1, "tag-close").unwrap(),
        json!({
            "order_class": "mleg",
            "qty": "1",
            "type": "limit",
            "limit_price": "-1.68",
            "time_in_force": "day",
            "client_order_id": "tag-close",
            "legs": [
                { "symbol": "UVXY261218C00024000", "ratio_qty": "2", "side": "sell",
                  "position_intent": "sell_to_close" },
                { "symbol": "UVXY261218C00025000", "ratio_qty": "1", "side": "buy",
                  "position_intent": "buy_to_close" },
            ],
        })
    );
    // Only the single call bought: a plain sale, a nickel under the bid.
    let single = plan.close(1, 0, "tag-close").unwrap();
    assert_eq!(
        (&single["qty"], &single["side"], &single["limit_price"]),
        (&json!("1"), &json!("sell"), &json!("1.45"))
    );
    assert_eq!(single["position_intent"], "sell_to_close");
    assert_eq!(plan.close(0, 0, "tag-close"), None);
}

// The run.

/// What the broker does with each of the probe's orders.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Fill,
    Rest,
    Reject,
}

#[derive(Default)]
struct Book {
    /// (id, client order id, status).
    orders: Vec<(String, String, String)>,
    log: Vec<String>,
}

#[derive(Clone)]
struct Broker {
    book: Arc<Mutex<Book>>,
    single: Does,
    spread: Does,
    cover: Does,
    close: Does,
}

impl Broker {
    fn filling() -> Self {
        Self {
            book: Arc::default(),
            single: Does::Fill,
            spread: Does::Fill,
            cover: Does::Rest,
            close: Does::Fill,
        }
    }

    fn does(&self, client_order_id: &str) -> Does {
        match client_order_id.rsplit('-').next().unwrap() {
            "single" => self.single,
            "spread" => self.spread,
            "cover" => self.cover,
            "close" => self.close,
            other => panic!("an order the probe should not send: {other}"),
        }
    }

    fn log(&self) -> Vec<String> {
        self.book.lock().unwrap().log.clone()
    }
}

fn reply(status: u16, body: impl Into<String>) -> Result<HttpResponse, TransportError> {
    Ok(HttpResponse {
        status,
        body: body.into(),
    })
}

impl Transport for Broker {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut book = self.book.lock().unwrap();
        let path = request.url.path().to_string();
        let order = |id: &str, client: &str, status: &str| {
            json!({ "id": id, "client_order_id": client, "status": status }).to_string()
        };
        match (request.method, path.as_str()) {
            (Method::Post, "/v2/orders") => {
                let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
                let client = body["client_order_id"].as_str().unwrap().to_string();
                let step = client.rsplit('-').next().unwrap().to_string();
                book.log.push(format!("POST {step}"));
                if self.does(&client) == Does::Reject {
                    return reply(403, r#"{"message":"insufficient options buying power"}"#);
                }
                let id = format!("real-{}", book.orders.len() + 1);
                book.orders
                    .push((id.clone(), client.clone(), "accepted".into()));
                reply(200, order(&id, &client, "accepted"))
            }
            (Method::Get, "/v2/positions") => {
                book.log.push("GET positions".into());
                reply(200, "[]")
            }
            (Method::Get, "/v2/account/activities/FILL") => {
                book.log.push("GET fills".into());
                reply(200, "[]")
            }
            (Method::Get, "/v2/options/contracts") => {
                let asked = request.url.query().unwrap_or_default().to_string();
                book.log.push(format!("GET contracts {asked}"));
                reply(200, r#"{"option_contracts":[]}"#)
            }
            (method, path) if path.starts_with("/v2/orders/") => {
                let id = path.trim_start_matches("/v2/orders/");
                let does = {
                    let (_, client, _) = book.orders.iter().find(|o| o.0 == id).unwrap();
                    self.does(client)
                };
                let (_, client, status) = book.orders.iter_mut().find(|o| o.0 == id).unwrap();
                match method {
                    Method::Delete => {
                        *status = "canceled".into();
                        let step = client.rsplit('-').next().unwrap().to_string();
                        book.log.push(format!("DELETE {step}"));
                        reply(204, "")
                    }
                    _ => {
                        if does == Does::Fill && status == "accepted" {
                            *status = "filled".into();
                        }
                        reply(200, order(id, client, status))
                    }
                }
            }
            other => panic!("an unexpected call: {other:?}"),
        }
    }
}

async fn run(broker: &Broker) -> fill_probe::FillRun {
    let client = RestClient::new(
        broker.clone(),
        Credentials::new("key", "secret"),
        RestConfig::alpaca(Environment::Paper),
    );
    fill_probe::run(&client, &planned(), "tag", Patience::default()).await
}

#[tokio::test(start_paused = true)]
async fn m7_07_the_probe_buys_tests_cover_sells_and_reads_in_that_order() {
    let broker = Broker::filling();
    let done = run(&broker).await;
    assert_eq!(done.single, Outcome::Filled);
    assert_eq!(done.spread, Some(Outcome::Filled));
    // Taken and cancelled: the long held counted as cover.
    assert_eq!(done.cover, Some(Outcome::Cancelled));
    assert_eq!(done.close, Some(Outcome::Filled));
    assert!(!done.left_open());
    assert_eq!(
        broker.log(),
        [
            "POST single",
            "POST spread",
            "POST cover",
            "DELETE cover",
            "GET positions",
            "GET fills",
            "POST close",
            "GET positions",
            "GET fills",
            "GET contracts underlying_symbols=BRK.B&limit=3",
        ]
    );
    // The closing order was the 2:1 one.
    let close = done
        .calls
        .iter()
        .find(|c| c.step == "close" && c.method == "POST")
        .unwrap();
    let legs = &close.request.as_ref().unwrap()["legs"];
    assert_eq!(
        (&legs[0]["ratio_qty"], &legs[1]["ratio_qty"]),
        (&json!("2"), &json!("1"))
    );
    // Orders are read with their legs.
    assert!(done.calls.iter().any(|c| c.path.ends_with("?nested=true")));
}

#[tokio::test(start_paused = true)]
async fn m7_07_a_refused_cover_test_is_recorded_and_everything_is_still_sold() {
    let broker = Broker {
        cover: Does::Reject,
        ..Broker::filling()
    };
    let done = run(&broker).await;
    assert_eq!(done.cover, Some(Outcome::Rejected));
    assert_eq!(done.close, Some(Outcome::Filled));
    assert!(!done.left_open());
    let refused = done
        .calls
        .iter()
        .find(|c| c.step == "cover" && c.method == "POST")
        .unwrap();
    assert_eq!(refused.status, 403);
    assert!(refused.body.contains("insufficient options buying power"));
}

#[tokio::test(start_paused = true)]
async fn m7_07_a_single_leg_that_does_not_fill_is_cancelled_and_nothing_else_is_sent() {
    let broker = Broker {
        single: Does::Rest,
        ..Broker::filling()
    };
    let done = run(&broker).await;
    assert_eq!(done.single, Outcome::Cancelled);
    assert_eq!((done.spread, done.cover, done.close), (None, None, None));
    assert!(!done.left_open());
    let log = broker.log();
    assert_eq!(&log[..2], ["POST single", "DELETE single"]);
    assert!(
        !log.iter()
            .any(|l| l.starts_with("POST s") && l != "POST single")
    );
}

#[tokio::test(start_paused = true)]
async fn m7_07_a_spread_that_does_not_fill_leaves_one_call_to_sell_alone() {
    let broker = Broker {
        spread: Does::Rest,
        ..Broker::filling()
    };
    let done = run(&broker).await;
    assert_eq!(done.spread, Some(Outcome::Cancelled));
    assert_eq!(done.close, Some(Outcome::Filled));
    let close = done
        .calls
        .iter()
        .find(|c| c.step == "close" && c.method == "POST")
        .unwrap();
    let order = close.request.as_ref().unwrap();
    assert_eq!(
        (&order["qty"], &order["side"]),
        (&json!("1"), &json!("sell"))
    );
    assert_eq!(order.get("legs"), None);
    assert!(!done.left_open());
}

#[tokio::test(start_paused = true)]
async fn m7_07_a_closing_order_that_does_not_fill_is_said_to_leave_a_position() {
    for close in [Does::Rest, Does::Reject] {
        let broker = Broker {
            close,
            ..Broker::filling()
        };
        let done = run(&broker).await;
        assert_ne!(done.close, Some(Outcome::Filled));
        assert!(done.left_open());
    }
}

// What is saved.

#[test]
fn m7_07_identifiers_are_replaced_by_stand_ins_that_keep_what_was_the_same() {
    let order = "3f2c1a9e-5b7d-4c1e-9a2f-6d8e0b4c7a11";
    let leg = "9b8a7c6d-1e2f-4a3b-8c4d-5e6f7a8b9c0d";
    let execution = "0a1b2c3d-4e5f-4a6b-9c7d-8e9f0a1b2c3d";
    let mut names = Pseudonyms::default();
    let first = names.redact(json!({
        "stream": "trade_updates",
        "data": {
            "event": "fill",
            "event_id": "01JE5X",
            "execution_id": execution,
            "qty": "1",
            "price": "0.50",
            "order": {
                "id": order,
                "client_order_id": "vega-m7-07-1-spread",
                "account_id": "PA3ABCDEFGHI",
                "legs": [{ "id": leg, "symbol": "UVXY261218C00024000" }],
            },
        },
    }));
    let data = &first["data"];
    assert_eq!(data["order"]["id"], "id-1");
    assert_eq!(data["order"]["legs"][0]["id"], "id-2");
    assert_eq!(data["order"]["client_order_id"], "client-1");
    assert_eq!(data["execution_id"], "exec-1");
    assert_eq!(data["event_id"], "event-1");
    assert_eq!(data["order"]["account_id"], "REDACTED");
    // What is not an identifier is kept as sent.
    assert_eq!(data["order"]["legs"][0]["symbol"], "UVXY261218C00024000");
    assert_eq!(
        (&data["qty"], &data["price"]),
        (&json!("1"), &json!("0.50"))
    );

    // Later, elsewhere: the same order under another member's name, and a
    // new execution.
    let later = names.redact(json!([
        { "activity_type": "FILL", "id": "20261201::abc", "order_id": leg },
        { "execution_id": "ffffffff-0000-4000-8000-000000000000", "order": { "id": order } },
    ]));
    assert_eq!(later[0]["order_id"], "id-2");
    assert_eq!(later[0]["id"], "id-3");
    assert_eq!(later[1]["order"]["id"], "id-1");
    assert_eq!(later[1]["execution_id"], "exec-2");

    // Nothing left that the recorder's scan would refuse to write, and no
    // real identifier anywhere.
    for value in [&first, &later] {
        let text = value.to_string();
        assert_eq!(record::scan(&text).unwrap(), []);
        for real in [order, leg, execution, "PA3ABCDEFGHI", "vega-m7-07-1-spread"] {
            assert!(!text.contains(real), "{real} survived");
        }
    }
}

#[test]
fn m7_07_the_summary_lists_each_fill_with_the_units_it_was_reported_in() {
    let events = [
        json!({ "stream": "listening", "data": { "streams": ["trade_updates"] } }),
        json!({ "stream": "trade_updates", "data": { "event": "new", "order": { "id": "id-1" } } }),
        json!({
            "stream": "trade_updates",
            "data": {
                "event": "fill",
                "execution_id": "exec-1",
                "qty": "1",
                "price": "-1.70",
                "timestamp": "2026-12-01T15:00:04Z",
                "order": {
                    "id": "id-1",
                    "order_class": "mleg",
                    "qty": "1",
                    "filled_qty": "1",
                    "filled_avg_price": "-1.70",
                    "legs": [
                        { "id": "id-2", "symbol": "UVXY261218C00024000", "ratio_qty": "2",
                          "qty": "2", "filled_qty": "2", "filled_avg_price": "1.50" },
                        { "id": "id-3", "symbol": "UVXY261218C00025000", "ratio_qty": "1",
                          "qty": "1", "filled_qty": "1", "filled_avg_price": "1.30" },
                    ],
                },
            },
        }),
    ];
    let shapes = fill_probe::fill_shapes(&events);
    let shapes = shapes.as_array().unwrap();
    assert_eq!(shapes.len(), 1);
    let fill = &shapes[0];
    assert_eq!(fill["event"], "fill");
    assert_eq!(
        (&fill["qty"], &fill["order_qty"]),
        (&json!("1"), &json!("1"))
    );
    assert_eq!(fill["execution_id"], "exec-1");
    assert_eq!(fill["legs"][0]["filled_qty"], "2");
    assert_eq!(fill["legs"][1]["filled_avg_price"], "1.30");
    // A fill with no legs says so, not an empty list.
    let single = fill_probe::fill_shapes(&[json!({
        "stream": "trade_updates",
        "data": { "event": "partial_fill", "qty": "1", "price": "1.60",
                  "order": { "id": "id-9", "symbol": "UVXY261218C00024000" } },
    })]);
    assert_eq!(single[0]["legs"], Value::Null);
    assert_eq!(single[0]["order_symbol"], "UVXY261218C00024000");
}

#[test]
fn m7_07_an_order_id_in_a_recorded_path_gets_the_orders_stand_in() {
    let order = "3f2c1a9e-5b7d-4c1e-9a2f-6d8e0b4c7a11";
    let mut names = Pseudonyms::default();
    let calls = names.redact(json!([
        { "path": "/v2/orders", "reply": { "id": order } },
        { "path": format!("/v2/orders/{order}?nested=true"), "reply": { "id": order } },
        { "path": format!("/v2/orders/{order}"), "reply": null },
        { "path": "/v2/account/activities/FILL?direction=desc&page_size=20", "reply": [] },
    ]));
    assert_eq!(calls[0]["path"], "/v2/orders");
    assert_eq!(calls[1]["path"], "/v2/orders/id-1?nested=true");
    assert_eq!(calls[2]["path"], "/v2/orders/id-1");
    assert_eq!(calls[1]["reply"]["id"], "id-1");
    assert_eq!(
        calls[3]["path"],
        "/v2/account/activities/FILL?direction=desc&page_size=20"
    );
    assert!(!calls.to_string().contains(order));
}
