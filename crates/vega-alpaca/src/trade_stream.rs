//! Alpaca's trading stream: order updates as they happen.
//!
//! One websocket on the trading host, JSON in both directions (Alpaca may
//! send it in text or binary frames; both are read). The client
//! authenticates, listens to `trade_updates`, then turns each update into
//! an [`OrderUpdate`] for the [`vega_domain::OrderTracker`]. A dropped
//! connection is reopened after a backoff; refused keys end the stream.
//!
//! Updates missed while disconnected are not replayed by Alpaca. Whoever
//! consumes the stream rereads its open orders over REST whenever
//! [`StreamStats::listens`] moves: that is once the stream is listening
//! again, where [`StreamStats::reconnects`] moves before the new connection
//! is even opened, so a reread then could miss a fill that lands before the
//! stream listens. The tracker applies each fill once, so overlap is
//! harmless.
//!
//! Event names follow Alpaca's documentation and M4-10's recorded updates;
//! the shape of fills, single-leg and multi-leg, is as the M7-07 probe
//! recorded them (`fixtures/alpaca/recorded/paper_fill_events.json`).

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use url::Url;
use vega_app::secrets::Credentials;
use vega_domain::{Decimal, Environment, Execution, LegPrice, OrderUpdate, Timestamp, TradeEvent};

use crate::stream::{Connector, StreamConfig, StreamError, StreamStats};

/// The trading stream for `environment`.
pub fn trade_stream_url(environment: Environment) -> Url {
    let mut url = crate::rest::trading_url(environment);
    url.set_scheme("wss").expect("https becomes wss");
    url.set_path("/stream");
    url
}

/// Said when a rejection comes without a reason.
pub const NO_REASON: &str = "rejected by Alpaca without a reason";

enum Ended {
    ConsumerGone,
    Fatal(StreamError),
    Lost { listening: bool },
}

/// Alpaca's trading stream. `Debug` never shows the keys.
pub struct TradeStream<C> {
    connector: C,
    keys: Credentials,
    config: StreamConfig,
    stats: Arc<StreamStats>,
    /// Every JSON message received, passed on as it came, for recording.
    tap: Option<mpsc::UnboundedSender<Value>>,
}

impl<C> fmt::Debug for TradeStream<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TradeStream")
            .field("keys", &self.keys)
            .field("config", &self.config)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl<C: Connector> TradeStream<C> {
    pub fn new(connector: C, keys: Credentials, config: StreamConfig) -> Self {
        Self {
            connector,
            keys,
            config,
            stats: Arc::default(),
            tap: None,
        }
    }

    /// The same stream, also handing every JSON message it receives,
    /// control messages included, to `tap` as it came: how a probe records
    /// Alpaca's own payloads (M4-10). Messages carry no keys.
    pub fn with_tap(mut self, tap: mpsc::UnboundedSender<Value>) -> Self {
        self.tap = Some(tap);
        self
    }

    pub fn stats(&self) -> Arc<StreamStats> {
        Arc::clone(&self.stats)
    }

    /// Streams order updates into `updates` until the receiver is dropped
    /// (`Ok`) or the keys are refused (`Err`).
    pub async fn run(&self, updates: mpsc::Sender<OrderUpdate>) -> Result<(), StreamError> {
        let mut backoff = self.config.first_backoff;
        loop {
            let listening = match self.session(&updates).await {
                Ended::ConsumerGone => return Ok(()),
                Ended::Fatal(error) => {
                    tracing::warn!(%error, "alpaca trade stream stopped");
                    return Err(error);
                }
                Ended::Lost { listening } => listening,
            };
            let wait = if listening {
                self.config.first_backoff
            } else {
                backoff
            };
            backoff = (wait * 2).min(self.config.max_backoff);
            tracing::info!(?wait, "alpaca trade stream will reconnect");
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = updates.closed() => return Ok(()),
            }
            self.stats.count_reconnect();
        }
    }

    async fn session(&self, updates: &mpsc::Sender<OrderUpdate>) -> Ended {
        let mut socket = match self.connector.connect().await {
            Ok(socket) => socket,
            Err(error) => {
                tracing::warn!(%error, "alpaca trade stream could not connect");
                return Ended::Lost { listening: false };
            }
        };
        let auth = json!({
            "action": "auth",
            "key": self.keys.key_id(),
            "secret": self.keys.secret_key(),
        });
        if send(&mut socket, &auth).await.is_err() {
            return Ended::Lost { listening: false };
        }
        match self.next_control(&mut socket, "authorization").await {
            Ok(data) if data.get("status").and_then(Value::as_str) == Some("authorized") => {}
            Ok(data) => {
                let message = data
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("unauthorized")
                    .to_string();
                return Ended::Fatal(StreamError::AuthFailed { message });
            }
            Err(ended) => return ended,
        }
        let listen = json!({ "action": "listen", "data": { "streams": ["trade_updates"] } });
        if send(&mut socket, &listen).await.is_err() {
            return Ended::Lost { listening: false };
        }
        if let Err(ended) = self.next_control(&mut socket, "listening").await {
            return ended;
        }
        tracing::info!("alpaca trade stream listening");
        self.stats.count_listen();

        loop {
            let next = tokio::select! {
                next = socket.next() => next,
                () = updates.closed() => {
                    let _ = socket.close(None).await;
                    return Ended::ConsumerGone;
                }
            };
            let Some(message) = self.read(next) else {
                return Ended::Lost { listening: true };
            };
            let Some(message) = message else { continue };
            if message.get("stream").and_then(Value::as_str) != Some("trade_updates") {
                continue;
            }
            let Some(update) = message.get("data").and_then(order_update) else {
                tracing::debug!("alpaca trade stream skipped a malformed update");
                self.stats.count_malformed();
                continue;
            };
            if updates.send(update).await.is_err() {
                let _ = socket.close(None).await;
                return Ended::ConsumerGone;
            }
        }
    }

    /// The `data` of the next message on `stream`.
    async fn next_control<S>(
        &self,
        socket: &mut WebSocketStream<S>,
        stream: &str,
    ) -> Result<Value, Ended>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        loop {
            let next = socket.next().await;
            let Some(message) = self.read(next) else {
                return Err(Ended::Lost { listening: false });
            };
            if let Some(message) = message
                && message.get("stream").and_then(Value::as_str) == Some(stream)
            {
                return Ok(message.get("data").cloned().unwrap_or(Value::Null));
            }
        }
    }

    /// `None` when the connection is gone; `Some(None)` for a frame that is
    /// not a JSON message, which is counted and skipped.
    fn read(
        &self,
        next: Option<Result<Message, tokio_tungstenite::tungstenite::Error>>,
    ) -> Option<Option<Value>> {
        let bytes: Vec<u8> = match next {
            Some(Ok(Message::Text(text))) => text.as_bytes().to_vec(),
            Some(Ok(Message::Binary(bytes))) => bytes.to_vec(),
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                tracing::info!("alpaca trade stream connection lost");
                return None;
            }
            Some(Ok(_)) => return Some(None),
        };
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) => {
                if let Some(tap) = &self.tap {
                    let _ = tap.send(value.clone());
                }
                Some(Some(value))
            }
            Err(_) => {
                self.stats.count_malformed();
                Some(None)
            }
        }
    }
}

async fn send<S>(socket: &mut WebSocketStream<S>, message: &Value) -> Result<(), ()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    socket
        .send(Message::Text(message.to_string().into()))
        .await
        .map_err(|error| tracing::warn!(%error, "alpaca trade stream send failed"))
}

/// A `trade_updates` message's `data` as an update, or `None` when a field
/// the event needs is missing or unreadable.
pub fn order_update(data: &Value) -> Option<OrderUpdate> {
    let event_name = data.get("event")?.as_str()?;
    let order = data.get("order")?;
    let broker_id = order.get("id")?.as_str()?.to_string();
    let client_order_id = order
        .get("client_order_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let event = match event_name {
        "new" | "accepted" | "pending_new" => TradeEvent::Working,
        "partial_fill" => TradeEvent::PartialFill {
            execution: execution(data)?,
        },
        "fill" => TradeEvent::Fill {
            execution: execution(data)?,
        },
        "canceled" => TradeEvent::Canceled,
        "expired" => TradeEvent::Expired,
        "rejected" => TradeEvent::Rejected {
            reason: data
                .get("reason")
                .or_else(|| order.get("reject_reason"))
                .and_then(Value::as_str)
                .unwrap_or(NO_REASON)
                .to_string(),
        },
        "replaced" => TradeEvent::Replaced {
            by: order.get("replaced_by")?.as_str()?.to_string(),
        },
        other => TradeEvent::Other {
            name: other.to_string(),
        },
    };
    Some(OrderUpdate {
        broker_id,
        client_order_id,
        event,
    })
}

/// The fill a `fill` or `partial_fill` update reports.
///
/// A single-leg order's fill names its execution. A multi-leg order's does
/// not: Alpaca sends one update for the whole order, with `qty` in units of
/// the order and `price` the net per unit, and puts an execution on each
/// entry of `legs` instead (the M7-07 probe's recordings). Those ids,
/// joined, identify the fill.
///
/// Each leg's own price is kept (M10-03): a multi-leg fill's entries each
/// carry their `symbol` and `price`, and a single-leg fill's price is its
/// leg's. A leg entry without them leaves that leg's price unknown; the
/// fill is still a fill.
fn execution(data: &Value) -> Option<Execution> {
    let price = decimal(data.get("price")?)?;
    let leg_price = |symbol: Option<&Value>, price: Option<Decimal>| {
        Some(LegPrice {
            symbol: symbol?.as_str()?.to_string(),
            price: price?,
        })
    };
    let (id, legs) = match data.get("execution_id").and_then(Value::as_str) {
        Some(id) => {
            let symbol = data.get("order").and_then(|order| order.get("symbol"));
            let legs = leg_price(symbol, Some(price.abs())).into_iter().collect();
            (id.to_string(), legs)
        }
        None => {
            let legs = data.get("legs")?.as_array()?;
            let ids: Option<Vec<&str>> = legs
                .iter()
                .map(|leg| leg.get("execution_id")?.as_str())
                .collect();
            let ids = ids.filter(|ids| !ids.is_empty())?;
            let prices = legs
                .iter()
                .filter_map(|leg| leg_price(leg.get("symbol"), leg.get("price").and_then(decimal)))
                .collect();
            (ids.join("+"), prices)
        }
    };
    Some(Execution {
        id,
        qty: decimal(data.get("qty")?)?,
        price,
        at: Timestamp::from_str(data.get("timestamp")?.as_str()?).ok()?,
        legs,
    })
}

/// Alpaca writes quantities and prices as strings; numbers are read too.
fn decimal(value: &Value) -> Option<Decimal> {
    match value {
        Value::String(text) => Decimal::from_str(text).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}
