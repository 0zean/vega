//! The M1-11 probe: does Alpaca accept a 2:3 calendar back ratio as one
//! multi-leg order? It submits one limit order priced far from the market
//! in the paper account, watches it, cancels it and keeps every reply.
//!
//! This is a probe, not the order path. M4-03 maps reviewed orders and
//! M4-04 sends them; neither builds on this module.

use std::time::Duration;

use serde_json::{Value, json};
use vega_domain::{Decimal, OccSymbol};

use crate::http::{HttpResponse, Method, Transport};
use crate::record::{REDACTED, ZERO_ID};
use crate::rest::{RestClient, RestError};

/// Which way a leg trades.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

/// One leg of the probe order. Every leg opens a position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeLeg {
    pub symbol: OccSymbol,
    pub side: Side,
    pub ratio: u32,
}

/// F4's legs: sell 2 Dec-18 25 calls, buy 3 Jan-15 30 calls.
pub fn f4_legs() -> Vec<ProbeLeg> {
    let leg = |symbol: &str, side, ratio| ProbeLeg {
        symbol: OccSymbol::parse(symbol).expect("a valid OCC symbol"),
        side,
        ratio,
    };
    vec![
        leg("UVXY261218C00025000", Side::Sell, 2),
        leg("UVXY270115C00030000", Side::Buy, 3),
    ]
}

/// A limit far on the passive side of `net_mid`, a net debit per share
/// (negative for a credit): half the mid's size, and at least 0.50, below
/// it, rounded down to the cent. A limit that rounds to zero becomes a
/// 0.01 credit, which is still below any debit market.
pub fn far_limit(net_mid: Decimal) -> Decimal {
    let half = Decimal::new(5, 1);
    let distance = (net_mid.abs() * half).max(half);
    let limit = ((net_mid - distance) * Decimal::ONE_HUNDRED).floor() / Decimal::ONE_HUNDRED;
    if limit.is_zero() {
        Decimal::new(-1, 2)
    } else {
        limit
    }
}

/// The `POST /v2/orders` body: one unit of the legs, a day limit order.
pub fn order_body(legs: &[ProbeLeg], limit: Decimal, client_order_id: &str) -> Value {
    let legs: Vec<Value> = legs
        .iter()
        .map(|leg| {
            let (side, intent) = match leg.side {
                Side::Buy => ("buy", "buy_to_open"),
                Side::Sell => ("sell", "sell_to_open"),
            };
            json!({
                "symbol": leg.symbol.to_string(),
                "ratio_qty": leg.ratio.to_string(),
                "side": side,
                "position_intent": intent,
            })
        })
        .collect();
    json!({
        "order_class": "mleg",
        "qty": "1",
        "type": "limit",
        "limit_price": limit.normalize().to_string(),
        "time_in_force": "day",
        "client_order_id": client_order_id,
        "legs": legs,
    })
}

/// Members of an order that identify it, and their replacements.
const ORDER_IDENTIFIERS: &[(&str, &str)] = &[
    ("id", ZERO_ID),
    ("client_order_id", REDACTED),
    ("replaces", ZERO_ID),
    ("replaced_by", ZERO_ID),
];

/// An order payload, request or reply, with its order ids replaced at every
/// depth (legs carry their own), pretty-printed. A body that is not JSON is
/// kept as a JSON string.
pub fn redact_order(body: &str) -> String {
    let mut value = serde_json::from_str(body).unwrap_or_else(|_| Value::String(body.to_string()));
    redact(&mut value);
    let mut text = serde_json::to_string_pretty(&value).expect("a JSON value");
    text.push('\n');
    text
}

fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (name, replacement) in ORDER_IDENTIFIERS {
                if let Some(member @ Value::String(_)) = map.get_mut(*name) {
                    *member = Value::String((*replacement).to_string());
                }
            }
            map.values_mut().for_each(redact);
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

/// An order's `status`, if the body is an order.
pub fn status_of(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    value.get("status")?.as_str().map(str::to_string)
}

/// Statuses after which the order can change no more.
const FINAL: &[&str] = &[
    "filled",
    "canceled",
    "expired",
    "rejected",
    "done_for_day",
    "replaced",
    "stopped",
    "suspended",
];

/// Statuses the broker has not yet decided on.
const UNDECIDED: &[&str] = &["pending_new", "pending_review", "accepted_for_bidding"];

fn is_final(status: &str) -> bool {
    FINAL.contains(&status)
}

/// What happened to the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Alpaca took the order and it was cancelled unfilled.
    Accepted,
    /// Refused, at submission or soon after.
    Rejected,
    /// It filled: the paper account now holds the position.
    Filled,
    /// Taken, but the cancel was not confirmed; the order may still be open.
    LeftOpen,
}

/// Which call a reply answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Submit,
    /// A `GET` of the order.
    Look,
    Cancel,
}

/// One reply. A call that got no response has status 0 and the transport
/// error as its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub step: Step,
    pub status: u16,
    pub body: String,
}

impl Reply {
    fn of(step: Step, outcome: Result<HttpResponse, RestError>) -> Self {
        match outcome {
            Ok(response) => Self {
                step,
                status: response.status,
                body: response.body,
            },
            Err(e) => Self {
                step,
                status: 0,
                body: e.to_string(),
            },
        }
    }
}

/// Every reply in the order the calls were made, the order statuses seen,
/// and the verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeRun {
    pub replies: Vec<Reply>,
    pub statuses: Vec<String>,
    pub verdict: Verdict,
}

impl ProbeRun {
    /// The reply to the submission.
    pub fn submit(&self) -> &Reply {
        &self.replies[0]
    }
}

/// How long to keep looking at the order.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    pub every: Duration,
    pub looks: u32,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            every: Duration::from_secs(1),
            looks: 10,
        }
    }
}

/// Submits `body`, watches the order until Alpaca has decided, cancels it
/// unless it is already final, and watches until the cancel shows. Only a
/// submission that got no response at all is an error; after that, a
/// failed call is kept as a reply and the cancel is still tried.
pub async fn run<T: Transport>(
    client: &RestClient<T>,
    body: &Value,
    patience: Patience,
) -> Result<ProbeRun, RestError> {
    let submit = client
        .trading_once(Method::Post, "/v2/orders", Some(body.to_string()))
        .await?;
    let mut run = ProbeRun {
        statuses: status_of(&submit.body).into_iter().collect(),
        replies: vec![Reply::of(Step::Submit, Ok(submit))],
        verdict: Verdict::Rejected,
    };
    let submit = run.submit();
    if !(200..300).contains(&submit.status) {
        return Ok(run);
    }
    let id = serde_json::from_str::<Value>(&submit.body)
        .ok()
        .and_then(|v| v.get("id")?.as_str().map(str::to_string));
    let Some(id) = id else {
        run.verdict = Verdict::LeftOpen;
        return Ok(run);
    };
    let path = format!("/v2/orders/{id}");

    let mut status = run.statuses.last().cloned().unwrap_or_default();
    for _ in 0..patience.looks {
        if !UNDECIDED.contains(&status.as_str()) && !status.is_empty() {
            break;
        }
        tokio::time::sleep(patience.every).await;
        status = look(client, &path, &mut run).await.unwrap_or(status);
    }

    if !is_final(&status) {
        let cancel = client.trading_once(Method::Delete, &path, None).await;
        run.replies.push(Reply::of(Step::Cancel, cancel));
        for _ in 0..patience.looks {
            tokio::time::sleep(patience.every).await;
            status = look(client, &path, &mut run).await.unwrap_or(status);
            if is_final(&status) {
                break;
            }
        }
    }

    let seen = |s: &str| run.statuses.iter().any(|t| t == s);
    run.verdict = if seen("filled") || seen("partially_filled") {
        Verdict::Filled
    } else if seen("rejected") {
        Verdict::Rejected
    } else if status == "canceled" {
        Verdict::Accepted
    } else {
        Verdict::LeftOpen
    };
    Ok(run)
}

/// Looks at the order once; the status, if the reply carries one.
async fn look<T: Transport>(
    client: &RestClient<T>,
    path: &str,
    run: &mut ProbeRun,
) -> Option<String> {
    let reply = Reply::of(
        Step::Look,
        client.trading_once(Method::Get, path, None).await,
    );
    let status = status_of(&reply.body);
    run.replies.push(reply);
    let status = status?;
    if run.statuses.last() != Some(&status) {
        run.statuses.push(status.clone());
    }
    Some(status)
}
