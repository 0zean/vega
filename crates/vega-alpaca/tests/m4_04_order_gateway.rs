//! Plan unit M4-04: the order gateway and the trade stream. Check numbers
//! refer to docs/PLAN.md. Both run against in-memory servers on Tokio's
//! paused clock: a broker that holds orders and refuses a client order id
//! it already has, as Alpaca does, and a trading stream speaking JSON.

mod support;

use std::collections::BTreeSet;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use vega_alpaca::Credentials;
use vega_alpaca::gateway::{AlpacaGateway, GatewayError};
use vega_alpaca::http::{HttpRequest, HttpResponse, Method, Transport, TransportError};
use vega_alpaca::rest::RestClient;
use vega_alpaca::stream::{ConnectError, Connector, StreamConfig, StreamError};
use vega_alpaca::trade_stream::{NO_REASON, TradeStream};
use vega_domain::{
    Contract, Decimal, Expiry, Leg, OrderDraft, OrderState, OrderTracker, OrderUpdate, Permissions,
    Quantity, ReviewId, ReviewedOrder, Right, RiskSummary, Strategy, Strike, Symbol,
};

use support::{KEY_ID, SECRET_KEY};

// The order.

fn f4() -> Strategy {
    let call = |y, m, d, strike| {
        Contract::standard(
            Symbol::parse("UVXY").unwrap(),
            Expiry::from_ymd(y, m, d).unwrap(),
            Strike::parse(strike).unwrap(),
            Right::Call,
        )
    };
    Strategy::new([
        Leg::option(call(2026, 12, 18, "25"), Quantity::new(-2).unwrap()),
        Leg::option(call(2027, 1, 15, "30"), Quantity::new(3).unwrap()),
    ])
    .unwrap()
}

fn reviewed(limit: &str, id: u128) -> ReviewedOrder {
    let level_3 = Permissions {
        options_level: 3,
        shares_held: 0,
    };
    let risk = RiskSummary {
        max_loss: None,
        buying_power: None,
    };
    OrderDraft::open(&f4())
        .with_limit(Decimal::from_str(limit).unwrap())
        .review(&level_3, risk, ReviewId::new(id))
        .unwrap()
}

// A broker that holds orders.

#[derive(Default)]
struct Book {
    orders: Vec<Value>,
    received: Vec<HttpRequest>,
    /// Submissions the broker takes, whose reply is then lost.
    lose_replies: u32,
    /// Submissions lost before they reach the broker.
    lose_requests: u32,
    refuse: Option<(u16, &'static str)>,
}

#[derive(Clone, Default)]
struct Broker(Arc<Mutex<Book>>);

const TIMED_OUT: &str = "operation timed out";

impl Broker {
    fn gateway(&self) -> AlpacaGateway<Broker> {
        AlpacaGateway::new(RestClient::new(
            self.clone(),
            Credentials::new(KEY_ID, SECRET_KEY),
            support::config(),
        ))
    }

    fn book(&self) -> std::sync::MutexGuard<'_, Book> {
        self.0.lock().unwrap()
    }

    fn received(&self) -> Vec<HttpRequest> {
        self.book().received.clone()
    }

    /// Every client order id the broker was sent or asked about.
    fn client_ids_seen(&self) -> BTreeSet<String> {
        self.received()
            .iter()
            .filter_map(|r| {
                let in_body = r.body.as_deref().and_then(|b| {
                    let v: Value = serde_json::from_str(b).ok()?;
                    Some(v.get("client_order_id")?.as_str()?.to_string())
                });
                let in_query = r
                    .url
                    .query_pairs()
                    .find(|(k, _)| k == "client_order_id")
                    .map(|(_, v)| v.into_owned());
                in_body.or(in_query)
            })
            .collect()
    }
}

fn reply(status: u16, body: impl Into<String>) -> Result<HttpResponse, TransportError> {
    Ok(HttpResponse {
        status,
        body: body.into(),
    })
}

const NOT_FOUND: &str = r#"{"code":40410000,"message":"order not found"}"#;

impl Transport for Broker {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut book = self.book();
        book.received.push(request.clone());
        let body: Value = request
            .body
            .as_deref()
            .map(|b| serde_json::from_str(b).unwrap())
            .unwrap_or(Value::Null);
        let path = request.url.path().to_string();
        let find =
            |book: &Book, key: &str, value: &str| book.orders.iter().position(|o| o[key] == value);
        match (request.method, path.as_str()) {
            (Method::Post, "/v2/orders") => {
                if book.lose_requests > 0 {
                    book.lose_requests -= 1;
                    return Err(TransportError(TIMED_OUT.to_string()));
                }
                if let Some((status, message)) = book.refuse {
                    return reply(
                        status,
                        json!({ "code": 40310000, "message": message }).to_string(),
                    );
                }
                let client = body["client_order_id"].as_str().unwrap().to_string();
                if find(&book, "client_order_id", &client).is_some() {
                    return reply(
                        422,
                        r#"{"code":40010001,"message":"client_order_id must be unique"}"#,
                    );
                }
                let order = json!({
                    "id": format!("order-{}", book.orders.len() + 1),
                    "client_order_id": client,
                    "status": "accepted",
                    "order_class": body["order_class"],
                    "qty": body["qty"],
                    "limit_price": body["limit_price"],
                    "replaces": null,
                    "replaced_by": null,
                });
                book.orders.push(order.clone());
                if book.lose_replies > 0 {
                    book.lose_replies -= 1;
                    return Err(TransportError(TIMED_OUT.to_string()));
                }
                reply(200, order.to_string())
            }
            (Method::Get, "/v2/orders:by_client_order_id") => {
                let (_, client) = request
                    .url
                    .query_pairs()
                    .find(|(k, _)| k == "client_order_id")
                    .unwrap();
                match find(&book, "client_order_id", &client) {
                    Some(i) => reply(200, book.orders[i].to_string()),
                    None => reply(404, NOT_FOUND),
                }
            }
            (method, path) if path.starts_with("/v2/orders/") => {
                let id = path.trim_start_matches("/v2/orders/").to_string();
                let Some(i) = find(&book, "id", &id) else {
                    return reply(404, NOT_FOUND);
                };
                match method {
                    Method::Delete => {
                        book.orders[i]["status"] = "pending_cancel".into();
                        reply(204, "")
                    }
                    Method::Patch => {
                        let new_id = format!("order-{}", book.orders.len() + 1);
                        let mut order = book.orders[i].clone();
                        book.orders[i]["status"] = "replaced".into();
                        book.orders[i]["replaced_by"] = new_id.clone().into();
                        for field in ["qty", "limit_price", "client_order_id"] {
                            order[field] = body[field].clone();
                        }
                        order["id"] = new_id.into();
                        order["status"] = "pending_new".into();
                        order["replaces"] = id.into();
                        book.orders.push(order.clone());
                        reply(200, order.to_string())
                    }
                    _ => reply(405, "{}"),
                }
            }
            _ => reply(404, NOT_FOUND),
        }
    }
}

// A trading stream that speaks JSON.

#[derive(Clone)]
struct TradeServer {
    authorized: bool,
    frames: Vec<Value>,
    sent: Arc<Mutex<Vec<Value>>>,
}

impl TradeServer {
    fn new(frames: Vec<Value>) -> Self {
        Self {
            authorized: true,
            frames,
            sent: Arc::default(),
        }
    }

    async fn serve(self, io: DuplexStream) {
        let mut socket = tokio_tungstenite::accept_async(io).await.unwrap();
        let read = async |socket: &mut WebSocketStream<DuplexStream>| -> bool {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    self.sent
                        .lock()
                        .unwrap()
                        .push(serde_json::from_str(&text).unwrap());
                    true
                }
                _ => false,
            }
        };
        let say = |value: Value| Message::Text(value.to_string().into());
        if !read(&mut socket).await {
            return;
        }
        let status = if self.authorized {
            "authorized"
        } else {
            "unauthorized"
        };
        let _ = socket
            .send(say(json!({
                "stream": "authorization",
                "data": { "status": status, "action": "authenticate" },
            })))
            .await;
        if !self.authorized || !read(&mut socket).await {
            return;
        }
        let _ = socket
            .send(say(
                json!({ "stream": "listening", "data": { "streams": ["trade_updates"] } }),
            ))
            .await;
        for frame in &self.frames {
            // Alpaca has sent this stream's JSON in binary frames; mix both.
            let message = if frame["data"]["event"] == "fill" {
                Message::Binary(frame.to_string().into_bytes().into())
            } else {
                say(frame.clone())
            };
            if socket.send(message).await.is_err() {
                return;
            }
        }
        while read(&mut socket).await {}
    }
}

impl Connector for TradeServer {
    type Io = DuplexStream;

    async fn connect(&self) -> Result<WebSocketStream<DuplexStream>, ConnectError> {
        let (client, server) = tokio::io::duplex(1 << 16);
        tokio::spawn(self.clone().serve(server));
        let (socket, _) = tokio_tungstenite::client_async("ws://trading.mock/stream", client)
            .await
            .map_err(|e| ConnectError(e.to_string()))?;
        Ok(socket)
    }
}

fn update(event: &str, order: &str, extra: Value) -> Value {
    let mut data = json!({
        "event": event,
        "timestamp": "2026-11-30T15:00:00.123456Z",
        "order": {
            "id": order,
            "client_order_id": "vega-00000000000000000000000000000001",
            "order_class": "mleg",
            "qty": "3",
        },
    });
    if let (Value::Object(data), Value::Object(extra)) = (&mut data, extra) {
        for (k, v) in extra {
            if k == "order" {
                data["order"]
                    .as_object_mut()
                    .unwrap()
                    .extend(v.as_object().unwrap().clone());
            } else {
                data.insert(k, v);
            }
        }
    }
    json!({ "stream": "trade_updates", "data": data })
}

fn fill(event: &str, execution: &str, qty: &str) -> Value {
    update(
        event,
        "order-1",
        json!({ "execution_id": execution, "qty": qty, "price": "1.14" }),
    )
}

/// Runs the stream against `frames` and returns the first `n` updates.
async fn stream_updates(frames: Vec<Value>, n: usize) -> Vec<OrderUpdate> {
    let stream = TradeStream::new(
        TradeServer::new(frames),
        Credentials::new(KEY_ID, SECRET_KEY),
        StreamConfig::default(),
    );
    let (tx, mut rx) = mpsc::channel(16);
    let task = async move { stream.run(tx).await };
    let collect = async move {
        let mut got = Vec::new();
        while got.len() < n {
            got.push(rx.recv().await.unwrap());
        }
        got
    };
    let (result, got) = tokio::join!(task, collect);
    assert_eq!(result, Ok(()));
    got
}

fn states(updates: &[OrderUpdate]) -> (OrderTracker, Vec<OrderState>, Vec<bool>) {
    let mut tracker = OrderTracker::new();
    let mut states = Vec::new();
    let mut applied = Vec::new();
    for update in updates {
        applied.push(tracker.apply(update));
        states.push(tracker.get(&update.broker_id).unwrap().state.clone());
    }
    (tracker, states, applied)
}

// Check 1

#[tokio::test(start_paused = true)]
async fn m4_04_accepted_then_partial_fill_then_fill() {
    let updates = stream_updates(
        vec![
            update("new", "order-1", json!({})),
            fill("partial_fill", "exec-1", "1"),
            fill("fill", "exec-2", "2"),
        ],
        3,
    )
    .await;
    let (tracker, states, _) = states(&updates);
    assert_eq!(
        states,
        [
            OrderState::Working,
            OrderState::PartiallyFilled,
            OrderState::Filled
        ]
    );
    let order = tracker.get("order-1").unwrap();
    assert_eq!(order.filled(), Decimal::from(3));
    assert_eq!(
        order.executions[1].price,
        Decimal::from_str("1.14").unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn m4_04_the_stream_authenticates_then_listens_to_trade_updates() {
    let server = TradeServer::new(vec![update("new", "order-1", json!({}))]);
    let sent = Arc::clone(&server.sent);
    let stream = TradeStream::new(
        server,
        Credentials::new(KEY_ID, SECRET_KEY),
        StreamConfig::default(),
    );
    let (tx, mut rx) = mpsc::channel(4);
    let run = async move { stream.run(tx).await };
    let take = async move { rx.recv().await.unwrap() };
    let (_, first) = tokio::join!(run, take);
    assert_eq!(first.broker_id, "order-1");
    assert_eq!(
        *sent.lock().unwrap(),
        [
            json!({ "action": "auth", "key": KEY_ID, "secret": SECRET_KEY }),
            json!({ "action": "listen", "data": { "streams": ["trade_updates"] } }),
        ]
    );

    // Refused keys end the stream with a typed error.
    let refused = TradeStream::new(
        TradeServer {
            authorized: false,
            ..TradeServer::new(Vec::new())
        },
        Credentials::new(KEY_ID, SECRET_KEY),
        StreamConfig::default(),
    );
    let (tx, _rx) = mpsc::channel(1);
    assert!(matches!(
        refused.run(tx).await,
        Err(StreamError::AuthFailed { .. })
    ));
}

// Check 2

#[tokio::test(start_paused = true)]
async fn m4_04_a_rejection_carries_its_reason() {
    let broker = Broker::default();
    broker.book().refuse = Some((403, "insufficient options buying power"));
    assert_eq!(
        broker.gateway().place(&reviewed("1.14", 1)).await,
        Err(GatewayError::Rejected {
            reason: "insufficient options buying power".to_string()
        })
    );
    // Refused outright: sent once, and the broker holds nothing.
    assert_eq!(broker.received().len(), 1);
    assert!(broker.book().orders.is_empty());

    // Accepted, then rejected on the stream.
    let updates = stream_updates(
        vec![
            update("new", "order-1", json!({})),
            update("rejected", "order-1", json!({})),
        ],
        2,
    )
    .await;
    let (_, states, _) = states(&updates);
    assert_eq!(
        states[1],
        OrderState::Rejected {
            reason: NO_REASON.to_string()
        }
    );
}

// Check 3

#[tokio::test(start_paused = true)]
async fn m4_04_a_duplicated_fill_is_applied_once() {
    let updates = stream_updates(
        vec![
            fill("partial_fill", "exec-1", "1"),
            fill("partial_fill", "exec-1", "1"),
            fill("fill", "exec-2", "2"),
            fill("fill", "exec-2", "2"),
        ],
        4,
    )
    .await;
    let (tracker, states, applied) = states(&updates);
    assert_eq!(applied, [true, false, true, false]);
    assert_eq!(states[3], OrderState::Filled);
    let order = tracker.get("order-1").unwrap();
    assert_eq!(order.executions.len(), 2);
    assert_eq!(order.filled(), Decimal::from(3));
}

// Check 4

#[tokio::test(start_paused = true)]
async fn m4_04_a_timed_out_submission_is_retried_without_a_second_order() {
    // The broker took the order, but the reply was lost.
    let broker = Broker::default();
    broker.book().lose_replies = 1;
    let order = reviewed("1.14", 1);
    let submitted = broker.gateway().place(&order).await.unwrap();
    assert_eq!(submitted.broker_id, "order-1");
    assert_eq!(broker.book().orders.len(), 1);
    assert_eq!(
        broker.client_ids_seen(),
        BTreeSet::from(["vega-00000000000000000000000000000001".to_string()])
    );
    // It looked before sending again, found the order, and did not resend.
    let calls: Vec<_> = broker
        .received()
        .iter()
        .map(|r| (r.method, r.url.path().to_string()))
        .collect();
    assert_eq!(
        calls,
        [
            (Method::Post, "/v2/orders".to_string()),
            (Method::Get, "/v2/orders:by_client_order_id".to_string()),
        ]
    );

    // Lost before it arrived: the lookup finds nothing, so it is sent again.
    let broker = Broker::default();
    broker.book().lose_requests = 1;
    let submitted = broker.gateway().place(&order).await.unwrap();
    assert_eq!(submitted.broker_id, "order-1");
    assert_eq!(broker.book().orders.len(), 1);
    assert_eq!(broker.client_ids_seen().len(), 1);
    assert_eq!(broker.received().len(), 3);

    // Sending the same review again is refused as a duplicate and answered
    // with the order already held.
    let again = broker.gateway().place(&order).await.unwrap();
    assert_eq!(again.broker_id, "order-1");
    assert_eq!(broker.book().orders.len(), 1);
}

// Check 5

#[tokio::test(start_paused = true)]
async fn m4_04_cancel_and_replace() {
    let broker = Broker::default();
    let gateway = broker.gateway();
    let first = gateway.place(&reviewed("1.14", 1)).await.unwrap();
    let mut tracker = OrderTracker::new();
    tracker.track(&first);

    gateway.cancel(&first.broker_id).await.unwrap();
    let last = broker.received().pop().unwrap();
    assert_eq!(
        (last.method, last.url.path()),
        (Method::Delete, "/v2/orders/order-1")
    );
    let updates = stream_updates(vec![update("canceled", "order-1", json!({}))], 1).await;
    assert!(tracker.apply(&updates[0]));
    assert_eq!(tracker.get("order-1").unwrap().state, OrderState::Canceled);

    // Replace: the same legs at a new limit, under a new review.
    let broker = Broker::default();
    let gateway = broker.gateway();
    let first = gateway.place(&reviewed("1.14", 1)).await.unwrap();
    let second = gateway.replace(&first, &reviewed("1.20", 2)).await.unwrap();
    assert_eq!(second.broker_id, "order-2");
    assert_eq!(second.replaces.as_deref(), Some("order-1"));
    assert_ne!(second.client_order_id, first.client_order_id);
    let patch = broker.received().pop().unwrap();
    assert_eq!(
        (patch.method, patch.url.path()),
        (Method::Patch, "/v2/orders/order-1")
    );
    assert_eq!(
        serde_json::from_str::<Value>(patch.body.as_deref().unwrap()).unwrap(),
        json!({
            "qty": "1",
            "limit_price": "1.20",
            "time_in_force": "day",
            "client_order_id": "vega-00000000000000000000000000000002",
        })
    );

    let mut tracker = OrderTracker::new();
    tracker.track(&first);
    tracker.track(&second);
    assert_eq!(
        tracker.get("order-1").unwrap().state,
        OrderState::Replaced {
            by: "order-2".to_string()
        }
    );
    assert_eq!(
        tracker.get("order-2").unwrap().replaces.as_deref(),
        Some("order-1")
    );
    // The stream's word on it changes nothing more.
    let updates = stream_updates(
        vec![update(
            "replaced",
            "order-1",
            json!({ "order": { "replaced_by": "order-2" } }),
        )],
        1,
    )
    .await;
    assert!(!tracker.apply(&updates[0]));

    // Alpaca replaces price and quantity, never legs.
    let other = OrderDraft::close(&f4())
        .with_limit(Decimal::from_str("-1.00").unwrap())
        .review(
            &Permissions {
                options_level: 3,
                shares_held: 0,
            },
            RiskSummary {
                max_loss: None,
                buying_power: None,
            },
            ReviewId::new(3),
        )
        .unwrap();
    assert_eq!(
        gateway.replace(&second, &other).await,
        Err(GatewayError::ReplaceChangesLegs)
    );
}
