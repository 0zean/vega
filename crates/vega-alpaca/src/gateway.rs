//! The order gateway: places, replaces and cancels orders on Alpaca's
//! trading host (docs/DESIGN.md sections 8 and 9).
//!
//! **Never twice.** Every order goes out under a client order id made from
//! its review ([`crate::orders::client_order_id`]). When a submission gets
//! no clear answer (no response, a timeout, a 429 or 5xx) it may still have
//! reached Alpaca, so before sending it again the gateway asks for the
//! order by that id, and takes the answer if there is one. A 422 is looked
//! up the same way: Alpaca refuses a client order id it already holds, and
//! that refusal means the earlier attempt landed. So however the network
//! behaves, one review is at most one order.
//!
//! **States** come from the trade stream ([`crate::trade_stream`]), not
//! from these replies: a cancel here is a request, and the order is
//! cancelled when the stream says so.

use serde_json::Value;
use vega_app::ports::{OrderGateway, PortError};
use vega_domain::{ReviewedOrder, SubmittedOrder};

use crate::http::{HttpResponse, Method, Transport};
use crate::orders::{OrderMappingError, order_request};
use crate::rest::{RestClient, RestError, error_message};

const ORDERS: &str = "/v2/orders";
const BY_CLIENT_ID: &str = "/v2/orders:by_client_order_id";

/// Why an order call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GatewayError {
    /// Alpaca refused the order, with its reason: buying power, a market
    /// closed to this order, a limit off the tick, and so on.
    #[error("Alpaca rejected the order: {reason}")]
    Rejected { reason: String },
    #[error("Alpaca refused the API keys ({status})")]
    Unauthorized { status: u16 },
    #[error(transparent)]
    Mapping(#[from] OrderMappingError),
    /// No clear answer on any attempt. The order may or may not exist:
    /// look it up by its client order id before reviewing it again.
    #[error("no clear answer from Alpaca after {attempts} attempts: {last}")]
    Unanswered { attempts: u32, last: String },
    /// A reply that is not the order it should be.
    #[error("unexpected reply: {0}")]
    Unreadable(String),
    /// Alpaca's replace changes the price and quantity of an order, never
    /// its legs.
    #[error("a replacement must have the same legs as the order it replaces")]
    ReplaceChangesLegs,
}

/// One attempt's outcome.
enum Outcome {
    Done(HttpResponse),
    /// May have reached Alpaca, or not.
    Unclear(String),
}

/// Orders through Alpaca's REST API, on a client of its own. A
/// [`RestClient`] is also an [`OrderGateway`] itself, which is how the
/// shell's account submits.
#[derive(Debug)]
pub struct AlpacaGateway<T> {
    client: RestClient<T>,
}

impl<T: Transport> AlpacaGateway<T> {
    pub fn new(client: RestClient<T>) -> Self {
        Self { client }
    }

    fn calls(&self) -> Calls<'_, T> {
        Calls {
            client: &self.client,
        }
    }

    /// Places `order`: `POST /v2/orders`.
    pub async fn place(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, GatewayError> {
        self.calls().place(order).await
    }

    /// Replaces `old` with `new`, which must have the same legs at a new
    /// price or quantity: `PATCH /v2/orders/{id}`. The reply is a new
    /// order, linked to the old one; the old one ends as replaced.
    pub async fn replace(
        &self,
        old: &SubmittedOrder,
        new: &ReviewedOrder,
    ) -> Result<SubmittedOrder, GatewayError> {
        self.calls().replace(old, new).await
    }

    /// Asks Alpaca to cancel the order: `DELETE /v2/orders/{id}`. Safe to
    /// resend, so it is retried on an unclear answer.
    pub async fn cancel(&self, broker_id: &str) -> Result<(), GatewayError> {
        self.calls().cancel(broker_id).await
    }
}

/// The gateway's calls on a borrowed client.
struct Calls<'a, T> {
    client: &'a RestClient<T>,
}

impl<T: Transport> Calls<'_, T> {
    /// Places `order`: `POST /v2/orders`.
    pub async fn place(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, GatewayError> {
        let request = order_request(order)?;
        let body = serde_json::to_string(&request).expect("an order body serialises");
        let reply = self
            .send_once(Method::Post, ORDERS, body, &request.client_order_id)
            .await?;
        submitted(order, &request.client_order_id, &reply, None)
    }

    /// Replaces `old` with `new`, which must have the same legs at a new
    /// price or quantity: `PATCH /v2/orders/{id}`. The reply is a new
    /// order, linked to the old one; the old one ends as replaced.
    pub async fn replace(
        &self,
        old: &SubmittedOrder,
        new: &ReviewedOrder,
    ) -> Result<SubmittedOrder, GatewayError> {
        if old.order.order().legs() != new.order().legs() {
            return Err(GatewayError::ReplaceChangesLegs);
        }
        let request = order_request(new)?;
        let body = serde_json::json!({
            "qty": request.qty,
            "limit_price": request.limit_price,
            "time_in_force": request.time_in_force,
            "client_order_id": request.client_order_id,
        })
        .to_string();
        let path = format!("{ORDERS}/{}", old.broker_id);
        let reply = self
            .send_once(Method::Patch, &path, body, &request.client_order_id)
            .await?;
        submitted(new, &request.client_order_id, &reply, Some(&old.broker_id))
    }

    /// Asks Alpaca to cancel the order: `DELETE /v2/orders/{id}`. Safe to
    /// resend, so it is retried on an unclear answer.
    pub async fn cancel(&self, broker_id: &str) -> Result<(), GatewayError> {
        let path = format!("{ORDERS}/{broker_id}");
        let attempts = self.client.config().max_attempts.get();
        let mut last = String::new();
        for attempt in 1..=attempts {
            if attempt > 1 {
                tokio::time::sleep(self.client.config().backoff(attempt - 1)).await;
            }
            match self.attempt(Method::Delete, &path, &[], None).await {
                Outcome::Done(reply) if success(&reply) => return Ok(()),
                Outcome::Done(reply) => return Err(refusal(&reply)),
                Outcome::Unclear(why) => last = why,
            }
        }
        Err(GatewayError::Unanswered { attempts, last })
    }

    /// Sends a request that creates an order under `client_order_id`, at
    /// most once in effect: after an unclear answer, the order is looked
    /// up by that id before the request goes again.
    async fn send_once(
        &self,
        method: Method,
        path: &str,
        body: String,
        client_order_id: &str,
    ) -> Result<Value, GatewayError> {
        let attempts = self.client.config().max_attempts.get();
        let mut last = String::new();
        for attempt in 1..=attempts {
            if attempt > 1 {
                tokio::time::sleep(self.client.config().backoff(attempt - 1)).await;
                match self.find(client_order_id).await {
                    Found::Order(order) => return Ok(order),
                    Found::Nothing => {}
                    Found::Unclear(why) => {
                        last = why;
                        continue;
                    }
                }
            }
            match self.attempt(method, path, &[], Some(body.clone())).await {
                Outcome::Done(reply) if success(&reply) => return order_of(&reply),
                Outcome::Done(reply) if reply.status == 422 => {
                    // Refused, or refused as a duplicate of an earlier
                    // attempt that landed: only a lookup can tell.
                    return match self.find(client_order_id).await {
                        Found::Order(order) => Ok(order),
                        _ => Err(refusal(&reply)),
                    };
                }
                Outcome::Done(reply) => return Err(refusal(&reply)),
                Outcome::Unclear(why) => last = why,
            }
        }
        Err(GatewayError::Unanswered { attempts, last })
    }

    /// The order sent under `client_order_id`, if Alpaca holds one.
    async fn find(&self, client_order_id: &str) -> Found {
        let query = [("client_order_id", client_order_id.to_string())];
        match self.attempt(Method::Get, BY_CLIENT_ID, &query, None).await {
            Outcome::Done(reply) if success(&reply) => match order_of(&reply) {
                Ok(order) => Found::Order(order),
                Err(e) => Found::Unclear(e.to_string()),
            },
            Outcome::Done(reply) if reply.status == 404 => Found::Nothing,
            Outcome::Done(reply) => Found::Unclear(format!("lookup answered {}", reply.status)),
            Outcome::Unclear(why) => Found::Unclear(why),
        }
    }

    async fn attempt(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<String>,
    ) -> Outcome {
        match self
            .client
            .trading_with_query(method, path, query, body)
            .await
        {
            Ok(reply) if reply.status == 429 || reply.status >= 500 => {
                tracing::info!(%path, status = reply.status, "alpaca order call unclear");
                Outcome::Unclear(format!("Alpaca answered {}", reply.status))
            }
            Ok(reply) => Outcome::Done(reply),
            Err(RestError::Transport { message, .. }) => {
                tracing::info!(%path, %message, "alpaca order call got no response");
                Outcome::Unclear(message)
            }
            Err(e) => Outcome::Unclear(e.to_string()),
        }
    }
}

enum Found {
    Order(Value),
    Nothing,
    Unclear(String),
}

fn success(reply: &HttpResponse) -> bool {
    (200..300).contains(&reply.status)
}

/// A definite refusal. On the trading host a 403 is an order Alpaca will
/// not take (buying power, a pattern-day-trading block), not bad keys,
/// which are a 401; so only a 401 is read as unauthorized.
fn refusal(reply: &HttpResponse) -> GatewayError {
    match reply.status {
        401 => GatewayError::Unauthorized { status: 401 },
        _ => GatewayError::Rejected {
            reason: error_message(&reply.body),
        },
    }
}

fn order_of(reply: &HttpResponse) -> Result<Value, GatewayError> {
    let order: Value = serde_json::from_str(&reply.body)
        .map_err(|_| GatewayError::Unreadable("an order reply that is not JSON".to_string()))?;
    if order.get("id").and_then(Value::as_str).is_none() {
        return Err(GatewayError::Unreadable(
            "an order reply without an id".to_string(),
        ));
    }
    Ok(order)
}

fn submitted(
    order: &ReviewedOrder,
    client_order_id: &str,
    reply: &Value,
    replaces: Option<&str>,
) -> Result<SubmittedOrder, GatewayError> {
    let text = |name: &str| reply.get(name).and_then(Value::as_str).map(str::to_string);
    if let Some(sent) = text("client_order_id")
        && sent != client_order_id
    {
        return Err(GatewayError::Unreadable(format!(
            "the reply is for client order id {sent}, not the one sent"
        )));
    }
    Ok(SubmittedOrder {
        order: order.clone(),
        broker_id: text("id").expect("checked by order_of"),
        client_order_id: client_order_id.to_string(),
        replaces: text("replaces").or(replaces.map(str::to_string)),
    })
}

impl<T: Transport> OrderGateway for AlpacaGateway<T> {
    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        self.place(order).await.map_err(port)
    }

    async fn cancel(&self, broker_id: &str) -> Result<(), PortError> {
        AlpacaGateway::cancel(self, broker_id).await.map_err(port)
    }
}

impl<T: Transport> OrderGateway for RestClient<T> {
    async fn submit(&self, order: &ReviewedOrder) -> Result<SubmittedOrder, PortError> {
        Calls { client: self }.place(order).await.map_err(port)
    }

    async fn cancel(&self, broker_id: &str) -> Result<(), PortError> {
        Calls { client: self }.cancel(broker_id).await.map_err(port)
    }
}

fn port(error: GatewayError) -> PortError {
    PortError::new(error.to_string())
}
