//! Plan unit M7-02, the adapter's side: reading an order back from Alpaca
//! (`GET /v2/orders:by_client_order_id`), which is how the shell finds
//! fills the trade stream never delivered (checks 3 and 4 in
//! `apps/desktop/src-tauri/tests/m7_02_fills.rs`). The filled order here is
//! written from Alpaca's documented order fields; the unfilled one is the
//! reply the M4-10 probe recorded.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use vega_alpaca::gateway::{AlpacaGateway, GatewayError, order_report};
use vega_alpaca::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_app::ports::OrderReport;
use vega_domain::{Decimal, Environment, OrderState, Timestamp};

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

/// An order as Alpaca returns it, with `changes` over an accepted one.
fn order(changes: Value) -> Value {
    let mut order = json!({
        "id": "order-1",
        "client_order_id": "vega-1",
        "status": "accepted",
        "order_class": "mleg",
        "qty": "2",
        "filled_qty": "0",
        "filled_avg_price": null,
        "filled_at": null,
        "limit_price": "1.14",
        "replaced_by": null,
        "replaces": null,
    });
    for (key, value) in changes.as_object().unwrap() {
        order[key] = value.clone();
    }
    order
}

#[test]
fn m7_02_a_filled_order_reports_its_units_average_price_and_time() {
    let report = order_report(&order(json!({
        "status": "filled",
        "filled_qty": "2",
        "filled_avg_price": "1.13",
        "filled_at": "2026-11-30T15:00:02.5Z",
    })))
    .unwrap();
    assert_eq!(
        report,
        OrderReport {
            broker_id: "order-1".into(),
            client_order_id: "vega-1".into(),
            state: OrderState::Filled,
            filled: dec("2"),
            average_price: Some(dec("1.13")),
            filled_at: Some(Timestamp::from_str("2026-11-30T15:00:02.5Z").unwrap()),
            // The order as written here names no symbol and no legs.
            leg_prices: Vec::new(),
        }
    );
}

#[test]
fn m7_02_every_status_maps_to_a_state_and_an_unknown_one_is_open() {
    let state = |changes: Value| order_report(&order(changes)).unwrap().state;
    for open in [
        "new",
        "accepted",
        "pending_new",
        "accepted_for_bidding",
        "pending_cancel",
        "pending_replace",
        "done_for_day",
        "held",
        "a_status_alpaca_adds_later",
    ] {
        assert_eq!(
            state(json!({ "status": open })),
            OrderState::Working,
            "{open}"
        );
    }
    // Open with something filled is partly filled, whatever it is called.
    for open in ["partially_filled", "pending_cancel"] {
        assert_eq!(
            state(json!({ "status": open, "filled_qty": "1" })),
            OrderState::PartiallyFilled,
            "{open}"
        );
    }
    assert_eq!(state(json!({ "status": "canceled" })), OrderState::Canceled);
    assert_eq!(state(json!({ "status": "expired" })), OrderState::Expired);
    assert_eq!(
        state(json!({ "status": "rejected", "reject_reason": "insufficient buying power" })),
        OrderState::Rejected {
            reason: "insufficient buying power".into()
        }
    );
    assert_eq!(
        state(json!({ "status": "replaced", "replaced_by": "order-2" })),
        OrderState::Replaced {
            by: "order-2".into()
        }
    );
    // A cancelled order keeps what filled before the cancel.
    let cancelled = order_report(&order(json!({
        "status": "canceled",
        "filled_qty": "1",
        "filled_avg_price": "1.12",
    })))
    .unwrap();
    assert_eq!(
        (cancelled.state, cancelled.filled),
        (OrderState::Canceled, dec("1"))
    );
}

#[test]
fn m7_02_an_order_missing_what_a_report_needs_is_unreadable() {
    for field in ["id", "client_order_id", "status"] {
        let mut broken = order(json!({}));
        broken.as_object_mut().unwrap().remove(field);
        assert!(
            matches!(order_report(&broken), Err(GatewayError::Unreadable(why)) if why.contains(field)),
            "{field}"
        );
    }
    let bad_quantity = order(json!({ "filled_qty": "two" }));
    assert!(matches!(
        order_report(&bad_quantity),
        Err(GatewayError::Unreadable(why)) if why.contains("filled_qty")
    ));
    let replaced_by_nothing = order(json!({ "status": "replaced" }));
    assert!(matches!(
        order_report(&replaced_by_nothing),
        Err(GatewayError::Unreadable(why)) if why.contains("replaced_by")
    ));
}

#[test]
fn m7_02_the_order_the_probe_recorded_reads_as_working_and_unfilled() {
    let replies: Value = serde_json::from_str(include_str!(
        "../../../fixtures/alpaca/recorded/round_trip_replies.json"
    ))
    .unwrap();
    let placed = replies
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["method"] == "POST" && call["path"] == "/v2/orders")
        .expect("the probe placed an order");
    let report = order_report(&placed["reply"]).unwrap();
    assert_eq!(report.state, OrderState::Working);
    assert_eq!(report.filled, Decimal::ZERO);
    assert_eq!(report.average_price, None);
    assert_eq!(report.filled_at, None);
}

// The call itself.

/// A broker that answers a lookup from a script, and records what it was
/// asked.
#[derive(Clone, Default)]
struct Lookups {
    replies: Arc<Mutex<Vec<Result<HttpResponse, TransportError>>>>,
    asked: Arc<Mutex<Vec<HttpRequest>>>,
}

impl Transport for Lookups {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        self.asked.lock().unwrap().push(request);
        self.replies.lock().unwrap().remove(0)
    }
}

fn gateway(
    replies: Vec<Result<HttpResponse, TransportError>>,
) -> (AlpacaGateway<Lookups>, Lookups) {
    let lookups = Lookups {
        replies: Arc::new(Mutex::new(replies)),
        asked: Arc::default(),
    };
    let mut config = RestConfig::alpaca(Environment::Paper);
    config.first_backoff = std::time::Duration::ZERO;
    let client = RestClient::new(lookups.clone(), Credentials::new("key", "secret"), config);
    (AlpacaGateway::new(client), lookups)
}

fn answer(status: u16, body: impl Into<String>) -> Result<HttpResponse, TransportError> {
    Ok(HttpResponse {
        status,
        body: body.into(),
    })
}

#[tokio::test]
async fn m7_02_report_asks_by_client_order_id_and_reads_the_order() {
    let filled =
        order(json!({ "status": "filled", "filled_qty": "2", "filled_avg_price": "1.13" }));
    let (gateway, lookups) = gateway(vec![answer(200, filled.to_string())]);
    let report = gateway.report("vega-1").await.unwrap().unwrap();
    assert_eq!(
        (report.state, report.filled),
        (OrderState::Filled, dec("2"))
    );

    let asked = lookups.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, Method::Get);
    assert_eq!(asked[0].url.path(), "/v2/orders:by_client_order_id");
    assert_eq!(
        asked[0].url.query_pairs().next().unwrap(),
        ("client_order_id".into(), "vega-1".into())
    );
}

#[tokio::test]
async fn m7_02_report_is_none_for_an_order_alpaca_does_not_hold() {
    let (gateway, _) = gateway(vec![answer(404, r#"{"message":"order not found"}"#)]);
    assert_eq!(gateway.report("vega-1").await.unwrap(), None);
}

#[tokio::test]
async fn m7_02_report_retries_an_unclear_answer_and_says_when_keys_are_refused() {
    // No response, then a 503, then the order: a read is safe to repeat.
    let (gateway, lookups) = gateway(vec![
        Err(TransportError("operation timed out".into())),
        answer(503, ""),
        answer(200, order(json!({})).to_string()),
    ]);
    assert_eq!(
        gateway.report("vega-1").await.unwrap().unwrap().state,
        OrderState::Working
    );
    assert_eq!(lookups.asked.lock().unwrap().len(), 3);

    // Refused keys are an answer, not something to retry or read as absent.
    let (gateway, lookups) = gateway_refused();
    assert_eq!(
        gateway.report("vega-1").await,
        Err(GatewayError::Unauthorized { status: 401 })
    );
    assert_eq!(lookups.asked.lock().unwrap().len(), 1);
}

fn gateway_refused() -> (AlpacaGateway<Lookups>, Lookups) {
    gateway(vec![answer(401, r#"{"message":"unauthorized"}"#)])
}
