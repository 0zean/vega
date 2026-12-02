//! The M7-07 probe: what does Alpaca actually send when an order fills?
//!
//! Everything before it was written from Alpaca's documentation and from
//! orders that were cancelled unfilled. This one buys, in the paper
//! account, the cheapest things that settle the open points, and sells
//! them again:
//!
//! 1. one call, bought with a marketable limit: a single-leg fill;
//! 2. a one-wide call spread on the same call, bought the same way: a
//!    multi-leg fill, which shows whether the stream reports the order, its
//!    legs or both, and in whose units;
//! 3. a short call one strike further out, covered only by the call bought
//!    in step 1 and priced far above the market so it rests: whether Alpaca
//!    counts a long already held as cover (M4-08's open point). It is
//!    cancelled either way;
//! 4. the account's positions and fill activities, read as they stand;
//! 5. everything bought is sold in one order, two of the long against one
//!    of the short: a closing fill with a 2:1 ratio, where units of the
//!    order and units of a leg differ;
//! 6. positions and fill activities again, and the contracts listed for
//!    `BRK.B`, to see the option root of a dotted underlying.
//!
//! This is a probe, not the order path: it writes its own order bodies so
//! that what it records is Alpaca's answer to a known request.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use vega_domain::{Decimal, NaiveDate, OccSymbol, Right};

use crate::http::{Method, Transport};
use crate::mapping::OptionSnapshot;
use crate::record::REDACTED;
use crate::rest::RestClient;

/// The most the probe will pay for its long call, per share: $500 a
/// contract. Dearer than that and it refuses to plan.
pub const MAX_ASK: Decimal = Decimal::from_parts(5, 0, 0, false, 0);

/// How far ahead the expiry must be, so nothing is exercised or assigned
/// while the probe holds it.
pub const MIN_DAYS: i64 = 7;

/// One contract and its market when the plan was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    pub symbol: OccSymbol,
    pub bid: Decimal,
    pub ask: Decimal,
}

/// The three calls the probe trades: consecutive strikes of one expiry, at
/// or above the underlying's price.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Bought alone, and again as the spread's long leg.
    pub long: Quoted,
    /// The spread's short leg.
    pub short: Quoted,
    /// Sold, far above the market, against the long held: the cover test.
    pub far: Quoted,
}

/// Picks the calls: the first expiry at least [`MIN_DAYS`] after `today`,
/// and its first three consecutive strikes at or above `spot` that are all
/// quoted on both sides, the lowest asking no more than [`MAX_ASK`].
pub fn plan(snapshots: &[OptionSnapshot], spot: Decimal, today: NaiveDate) -> Result<Plan, String> {
    let two_sided = |s: &&OptionSnapshot| {
        let (bid, ask) = (s.quote.bid().value(), s.quote.ask().value());
        bid > Decimal::ZERO && ask >= bid
    };
    let mut calls: Vec<&OptionSnapshot> = snapshots
        .iter()
        .filter(|s| s.symbol.right() == Right::Call)
        .filter(|s| (s.symbol.expiry().date() - today).num_days() >= MIN_DAYS)
        .filter(|s| s.symbol.strike().value() >= spot)
        .collect();
    calls.sort_by_key(|s| (s.symbol.expiry(), s.symbol.strike()));
    let expiry = calls
        .first()
        .map(|s| s.symbol.expiry())
        .ok_or("no call expires a week or more from now at or above the price")?;
    let strikes: Vec<&OptionSnapshot> = calls
        .into_iter()
        .filter(|s| s.symbol.expiry() == expiry)
        .collect();
    let quoted = |s: &OptionSnapshot| Quoted {
        symbol: s.symbol.clone(),
        bid: s.quote.bid().value(),
        ask: s.quote.ask().value(),
    };
    for three in strikes.windows(3) {
        if !three.iter().all(&two_sided) {
            continue;
        }
        if three[0].quote.ask().value() > MAX_ASK {
            return Err(format!(
                "{} asks {}, more than the {MAX_ASK} this probe will pay",
                three[0].symbol,
                three[0].quote.ask().value()
            ));
        }
        return Ok(Plan {
            long: quoted(three[0]),
            short: quoted(three[1]),
            far: quoted(three[2]),
        });
    }
    Err(format!(
        "{expiry:?} has no three consecutive calls above the price quoted on both sides"
    ))
}

fn cents_up(price: Decimal) -> Decimal {
    (price * Decimal::ONE_HUNDRED).ceil() / Decimal::ONE_HUNDRED
}

fn text(price: Decimal) -> String {
    format!("{:.2}", price)
}

/// A nickel: what a marketable limit gives up beyond the natural price.
fn pad() -> Decimal {
    Decimal::new(5, 2)
}

impl Plan {
    /// Step 1: buy one long call at its ask and a nickel.
    pub fn open_single(&self, client_order_id: &str) -> Value {
        json!({
            "symbol": self.long.symbol.to_string(),
            "qty": "1",
            "side": "buy",
            "position_intent": "buy_to_open",
            "type": "limit",
            "limit_price": text(cents_up(self.long.ask + pad())),
            "time_in_force": "day",
            "client_order_id": client_order_id,
        })
    }

    /// Step 2: buy the spread at its natural debit and a nickel.
    pub fn open_spread(&self, client_order_id: &str) -> Value {
        let natural = self.long.ask - self.short.bid;
        json!({
            "order_class": "mleg",
            "qty": "1",
            "type": "limit",
            "limit_price": text(cents_up(natural + pad())),
            "time_in_force": "day",
            "client_order_id": client_order_id,
            "legs": [
                leg(&self.long.symbol, 1, "buy", "buy_to_open"),
                leg(&self.short.symbol, 1, "sell", "sell_to_open"),
            ],
        })
    }

    /// Step 3: sell the far call at three times its ask, so it rests.
    pub fn cover_test(&self, client_order_id: &str) -> Value {
        let far = (self.far.ask * Decimal::from(3)).max(self.far.ask + Decimal::ONE);
        json!({
            "symbol": self.far.symbol.to_string(),
            "qty": "1",
            "side": "sell",
            "position_intent": "sell_to_open",
            "type": "limit",
            "limit_price": text(cents_up(far)),
            "time_in_force": "day",
            "client_order_id": client_order_id,
        })
    }

    /// Step 5: sell `longs` of the long call and buy back `shorts` of the
    /// short one, in one order, a nickel a contract worse than natural.
    /// With no shorts it is a single-leg sale. `None` with nothing to sell.
    pub fn close(&self, longs: u32, shorts: u32, client_order_id: &str) -> Option<Value> {
        if longs == 0 {
            return None;
        }
        if shorts == 0 {
            let limit = (self.long.bid - pad()).max(Decimal::new(1, 2));
            return Some(json!({
                "symbol": self.long.symbol.to_string(),
                "qty": longs.to_string(),
                "side": "sell",
                "position_intent": "sell_to_close",
                "type": "limit",
                "limit_price": text(limit),
                "time_in_force": "day",
                "client_order_id": client_order_id,
            }));
        }
        // Net per unit, positive a debit: usually a credit here.
        let natural = Decimal::from(shorts) * self.short.ask - Decimal::from(longs) * self.long.bid;
        let limit = natural + pad() * Decimal::from(longs + shorts);
        Some(json!({
            "order_class": "mleg",
            "qty": "1",
            "type": "limit",
            "limit_price": text(cents_up(limit)),
            "time_in_force": "day",
            "client_order_id": client_order_id,
            "legs": [
                leg(&self.long.symbol, longs, "sell", "sell_to_close"),
                leg(&self.short.symbol, shorts, "buy", "buy_to_close"),
            ],
        }))
    }
}

fn leg(symbol: &OccSymbol, ratio: u32, side: &str, intent: &str) -> Value {
    json!({
        "symbol": symbol.to_string(),
        "ratio_qty": ratio.to_string(),
        "side": side,
        "position_intent": intent,
    })
}

/// One call the probe made, as sent and as answered. A call that got no
/// response has status 0 and the transport's error as its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Which step of the probe it belongs to.
    pub step: &'static str,
    pub method: &'static str,
    pub path: String,
    pub request: Option<Value>,
    pub status: u16,
    pub body: String,
}

/// What became of an order the probe sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Filled,
    /// Taken, not filled in the time allowed, and cancelled.
    Cancelled,
    /// Refused at submission or soon after.
    Rejected,
    /// Its end was not seen: it may still be open.
    Unknown,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Filled => "filled",
            Self::Cancelled => "cancelled",
            Self::Rejected => "rejected",
            Self::Unknown => "unknown",
        }
    }
}

/// Everything the probe did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillRun {
    pub calls: Vec<Call>,
    pub single: Outcome,
    /// `None` when it was not tried because the single leg did not fill.
    pub spread: Option<Outcome>,
    /// The cover test: `Cancelled` means Alpaca took the short against the
    /// long held, `Rejected` that it did not.
    pub cover: Option<Outcome>,
    /// The closing order; `None` when nothing was bought.
    pub close: Option<Outcome>,
}

impl FillRun {
    /// Whether the account may be left holding something the probe bought,
    /// or with an order of its still open.
    pub fn left_open(&self) -> bool {
        let unsure = |o: Option<Outcome>| o == Some(Outcome::Unknown);
        let bought = self.single == Outcome::Filled || self.spread == Some(Outcome::Filled);
        self.single == Outcome::Unknown
            || unsure(self.spread)
            || unsure(self.cover)
            || self.cover == Some(Outcome::Filled)
            || (bought && self.close != Some(Outcome::Filled))
    }
}

/// How long to wait for an order to fill, and for a cancel to show.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    pub every: Duration,
    pub looks: u32,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            every: Duration::from_secs(1),
            looks: 20,
        }
    }
}

struct Runner<'a, T> {
    client: &'a RestClient<T>,
    patience: Patience,
    calls: Vec<Call>,
}

impl<T: Transport> Runner<'_, T> {
    async fn call(
        &mut self,
        step: &'static str,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        request: Option<&Value>,
    ) -> (u16, String) {
        let outcome = self
            .client
            .trading_with_query(method, path, query, request.map(Value::to_string))
            .await;
        let (status, body) = match outcome {
            Ok(response) => (response.status, response.body),
            Err(e) => (0, e.to_string()),
        };
        let mut shown = path.to_string();
        for (i, (name, value)) in query.iter().enumerate() {
            shown.push(if i == 0 { '?' } else { '&' });
            shown.push_str(&format!("{name}={value}"));
        }
        self.calls.push(Call {
            step,
            method: match method {
                Method::Get => "GET",
                Method::Post => "POST",
                Method::Patch => "PATCH",
                Method::Delete => "DELETE",
            },
            path: shown,
            request: request.cloned(),
            status,
            body: body.clone(),
        });
        (status, body)
    }

    /// The order's status, read with its legs.
    async fn look(&mut self, step: &'static str, id: &str) -> Option<String> {
        let path = format!("/v2/orders/{id}");
        let nested = [("nested", "true".to_string())];
        let (_, body) = self.call(step, Method::Get, &path, &nested, None).await;
        status_of(&body)
    }

    /// Sends `order` and waits for it to fill. With `rest` it is expected
    /// to rest instead: it is looked at twice and cancelled. An order still
    /// open when patience runs out is cancelled.
    async fn send(&mut self, step: &'static str, order: &Value, rest: bool) -> Outcome {
        let (status, body) = self
            .call(step, Method::Post, "/v2/orders", &[], Some(order))
            .await;
        if status == 0 {
            return Outcome::Unknown;
        }
        if !(200..300).contains(&status) {
            return Outcome::Rejected;
        }
        let Some(id) = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("id")?.as_str().map(str::to_string))
        else {
            return Outcome::Unknown;
        };
        let mut last = status_of(&body).unwrap_or_default();
        let looks = if rest { 2 } else { self.patience.looks };
        for _ in 0..looks {
            if let Some(end) = ended(&last) {
                return end;
            }
            tokio::time::sleep(self.patience.every).await;
            last = self.look(step, &id).await.unwrap_or(last);
        }
        if let Some(end) = ended(&last) {
            return end;
        }
        let path = format!("/v2/orders/{id}");
        self.call(step, Method::Delete, &path, &[], None).await;
        for _ in 0..self.patience.looks {
            tokio::time::sleep(self.patience.every).await;
            last = self.look(step, &id).await.unwrap_or(last);
            if let Some(end) = ended(&last) {
                return end;
            }
        }
        Outcome::Unknown
    }

    async fn read_account(&mut self, step: &'static str) {
        self.call(step, Method::Get, "/v2/positions", &[], None)
            .await;
        let recent = [
            ("direction", "desc".to_string()),
            ("page_size", "20".to_string()),
        ];
        self.call(
            step,
            Method::Get,
            "/v2/account/activities/FILL",
            &recent,
            None,
        )
        .await;
    }
}

fn status_of(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    value.get("status")?.as_str().map(str::to_string)
}

/// The outcome a final status means; `None` while the order can change.
fn ended(status: &str) -> Option<Outcome> {
    match status {
        "filled" => Some(Outcome::Filled),
        "canceled" | "expired" | "done_for_day" | "replaced" => Some(Outcome::Cancelled),
        "rejected" | "stopped" | "suspended" => Some(Outcome::Rejected),
        _ => None,
    }
}

/// Runs the probe's six steps on `plan`. Client order ids are `tag` and the
/// step's name. Nothing here returns early with a position left alone:
/// whatever was bought, the closing order is still sent.
pub async fn run<T: Transport>(
    client: &RestClient<T>,
    plan: &Plan,
    tag: &str,
    patience: Patience,
) -> FillRun {
    let mut runner = Runner {
        client,
        patience,
        calls: Vec::new(),
    };
    let id = |step: &str| format!("{tag}-{step}");

    let single = runner
        .send("single", &plan.open_single(&id("single")), false)
        .await;
    let mut spread = None;
    let mut cover = None;
    if single == Outcome::Filled {
        spread = Some(
            runner
                .send("spread", &plan.open_spread(&id("spread")), false)
                .await,
        );
        cover = Some(
            runner
                .send("cover", &plan.cover_test(&id("cover")), true)
                .await,
        );
    }
    runner.read_account("held").await;

    let longs = u32::from(single == Outcome::Filled) + u32::from(spread == Some(Outcome::Filled));
    let shorts = u32::from(spread == Some(Outcome::Filled));
    let mut close = None;
    if let Some(order) = plan.close(longs, shorts, &id("close")) {
        close = Some(runner.send("close", &order, false).await);
    }
    runner.read_account("after").await;

    let dotted = [
        ("underlying_symbols", "BRK.B".to_string()),
        ("limit", "3".to_string()),
    ];
    runner
        .call(
            "dotted",
            Method::Get,
            "/v2/options/contracts",
            &dotted,
            None,
        )
        .await;

    FillRun {
        calls: runner.calls,
        single,
        spread,
        cover,
        close,
    }
}

/// Replaces every identifier in recorded payloads with a numbered stand-in,
/// the same one each time the same value appears, so what was the same
/// order, execution or event can still be seen to be. One instance is used
/// for everything a run saves.
#[derive(Debug, Default)]
pub struct Pseudonyms {
    seen: BTreeMap<(&'static str, String), usize>,
    counts: BTreeMap<&'static str, usize>,
}

/// Members that identify something, and the kind of thing. Members that
/// name an order share one kind, so a leg's order can be matched to the
/// order update that reports it.
const IDENTIFIERS: &[(&str, &str)] = &[
    ("id", "id"),
    ("order_id", "id"),
    ("replaces", "id"),
    ("replaced_by", "id"),
    ("client_order_id", "client"),
    ("execution_id", "exec"),
    ("event_id", "event"),
];

/// Members blanked outright: they name the account.
const BLANKED: &[&str] = &["account_id", "account_number"];

impl Pseudonyms {
    /// `value` with its identifiers replaced, at every depth.
    pub fn redact(&mut self, mut value: Value) -> Value {
        self.walk(&mut value);
        value
    }

    fn walk(&mut self, value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (name, member) in map.iter_mut() {
                    if BLANKED.contains(&name.as_str()) {
                        *member = Value::String(REDACTED.to_string());
                    } else if name == "path"
                        && let Value::String(path) = member
                    {
                        *path = self.path(path);
                    } else if let Some((_, kind)) =
                        IDENTIFIERS.iter().find(|(n, _)| *n == name.as_str())
                        && let Value::String(text) = member
                    {
                        *text = self.name(kind, text);
                    } else {
                        self.walk(member);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.walk(item)),
            _ => {}
        }
    }

    /// A request path with any order id in it replaced: `GET
    /// /v2/orders/{id}` names the order as plainly as its reply does.
    fn path(&mut self, path: &str) -> String {
        let (route, query) = match path.split_once('?') {
            Some((route, query)) => (route, Some(query)),
            None => (path, None),
        };
        let segments: Vec<String> = route
            .split('/')
            .map(|segment| {
                if is_uuid(segment) {
                    self.name("id", segment)
                } else {
                    segment.to_string()
                }
            })
            .collect();
        match query {
            Some(query) => format!("{}?{query}", segments.join("/")),
            None => segments.join("/"),
        }
    }

    fn name(&mut self, kind: &'static str, real: &str) -> String {
        let next = self.counts.get(kind).copied().unwrap_or(0) + 1;
        let n = *self
            .seen
            .entry((kind, real.to_string()))
            .or_insert_with(|| {
                self.counts.insert(kind, next);
                next
            });
        format!("{kind}-{n}")
    }
}

/// Whether `text` has the shape of a UUID: 8-4-4-4-12 hex digits.
fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The calls as JSON, bodies parsed where they are JSON.
pub fn calls_json(calls: &[Call]) -> Value {
    Value::Array(
        calls
            .iter()
            .map(|call| {
                let reply = if call.body.trim().is_empty() {
                    Value::Null
                } else {
                    serde_json::from_str(&call.body).unwrap_or_else(|_| json!(call.body))
                };
                json!({
                    "step": call.step,
                    "method": call.method,
                    "path": call.path,
                    "http_status": call.status,
                    "request": call.request,
                    "reply": reply,
                })
            })
            .collect(),
    )
}

/// What each fill on the trading stream looked like: the questions M7-07's
/// first check asks, answered from the recorded `trade_updates` messages
/// (already redacted). One entry per `fill` or `partial_fill`.
pub fn fill_shapes(events: &[Value]) -> Value {
    let shape = |message: &Value| {
        let data = message.get("data")?;
        let event = data.get("event")?.as_str()?;
        if event != "fill" && event != "partial_fill" {
            return None;
        }
        let order = data.get("order").cloned().unwrap_or(Value::Null);
        let legs = order.get("legs").and_then(Value::as_array);
        Some(json!({
            "event": event,
            "order": order.get("id"),
            "order_class": order.get("order_class"),
            "order_symbol": order.get("symbol"),
            "order_qty": order.get("qty"),
            "order_filled_qty": order.get("filled_qty"),
            "order_filled_avg_price": order.get("filled_avg_price"),
            "execution_id": data.get("execution_id"),
            "qty": data.get("qty"),
            "price": data.get("price"),
            "position_qty": data.get("position_qty"),
            "timestamp": data.get("timestamp"),
            "legs": legs.map(|legs| legs
                .iter()
                .map(|leg| json!({
                    "order": leg.get("id"),
                    "symbol": leg.get("symbol"),
                    "ratio_qty": leg.get("ratio_qty"),
                    "qty": leg.get("qty"),
                    "filled_qty": leg.get("filled_qty"),
                    "filled_avg_price": leg.get("filled_avg_price"),
                }))
                .collect::<Vec<_>>()),
        }))
    };
    Value::Array(events.iter().filter_map(shape).collect())
}
