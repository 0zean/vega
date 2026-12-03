//! Alpaca's JSON payloads, field for field, as documented.
//!
//! Every field is optional here even when Alpaca documents it as always
//! present: deciding what is required, and naming the field that is missing,
//! is the mapper's job (`crate::mapping`). Fields this adapter does not use
//! are not declared, and serde ignores whatever else arrives, so a field
//! Alpaca adds later cannot break a page. Prices and amounts are `Decimal`,
//! which accepts both the JSON numbers of the market-data API and the strings
//! of the trading API.

use std::collections::BTreeMap;

use serde::Deserialize;
use vega_domain::Decimal;

/// One entry of `GET /v2/account/activities`, which mixes trade and
/// non-trade activities in one array. Only what option events need.
#[derive(Debug, Deserialize)]
pub(crate) struct ActivityRecord {
    pub id: Option<String>,
    pub activity_type: Option<String>,
    /// `YYYY-MM-DD`.
    pub date: Option<String>,
    pub symbol: Option<String>,
    pub qty: Option<Decimal>,
}

/// `GET /v2/stocks/{symbol}/bars`: one page of one symbol's bars. `bars` is
/// null, not an empty list, when the range holds none.
#[derive(Debug, Deserialize)]
pub(crate) struct BarsPage {
    pub bars: Option<Vec<BarRecord>>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BarRecord {
    /// RFC 3339: for a daily bar, midnight in New York as a UTC time.
    pub t: Option<String>,
    pub o: Option<Decimal>,
    pub h: Option<Decimal>,
    pub l: Option<Decimal>,
    pub c: Option<Decimal>,
    pub v: Option<Decimal>,
}

/// `GET /v1/corporate-actions`: one page, actions grouped by type. Only
/// the split types are declared.
#[derive(Debug, Deserialize)]
pub(crate) struct CorporateActionsPage {
    pub corporate_actions: Option<CorporateActions>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CorporateActions {
    pub reverse_splits: Option<Vec<SplitRecord>>,
    pub forward_splits: Option<Vec<SplitRecord>>,
}

/// A reverse or forward split; both carry these fields.
#[derive(Debug, Deserialize)]
pub(crate) struct SplitRecord {
    pub symbol: Option<String>,
    /// `YYYY-MM-DD`.
    pub ex_date: Option<String>,
    pub old_rate: Option<Decimal>,
    pub new_rate: Option<Decimal>,
}

/// `GET /v1beta1/options/snapshots/{underlying}`: one page of snapshots
/// keyed by OCC symbol.
#[derive(Debug, Deserialize)]
pub(crate) struct SnapshotsPage {
    pub snapshots: Option<BTreeMap<String, Snapshot>>,
    pub next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Snapshot {
    #[serde(rename = "latestQuote")]
    pub latest_quote: Option<LatestQuote>,
    /// Absent for 0DTE, zero-bid and non-converged contracts.
    #[serde(rename = "impliedVolatility")]
    pub implied_volatility: Option<f64>,
    /// Absent whenever `impliedVolatility` is.
    pub greeks: Option<Greeks>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LatestQuote {
    pub bp: Option<Decimal>,
    pub ap: Option<Decimal>,
    /// RFC 3339, nanosecond precision, UTC.
    pub t: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Greeks {
    pub delta: Option<f64>,
    pub gamma: Option<f64>,
    pub theta: Option<f64>,
    pub vega: Option<f64>,
    pub rho: Option<f64>,
}

/// `GET /v2/options/contracts` with `show_deliverables=true`.
#[derive(Debug, Deserialize)]
pub(crate) struct ContractsPage {
    pub option_contracts: Option<Vec<OptionContract>>,
    pub next_page_token: Option<String>,
}

/// `size` is deliberately not declared. It is not the multiplier and says
/// nothing about what one contract delivers; `deliverables` does.
#[derive(Debug, Deserialize)]
pub(crate) struct OptionContract {
    pub symbol: Option<String>,
    pub underlying_symbol: Option<String>,
    /// `YYYY-MM-DD`.
    pub expiration_date: Option<String>,
    /// `call` or `put`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// `american` or `european`.
    pub style: Option<String>,
    pub strike_price: Option<Decimal>,
    pub multiplier: Option<Decimal>,
    pub deliverables: Option<Vec<DeliverableItem>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DeliverableItem {
    /// `equity` or `cash`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub symbol: Option<String>,
    /// Shares for an equity deliverable, dollars for cash.
    pub amount: Option<Decimal>,
}

/// `GET /v2/account`. Identifiers (`id`, `account_number`) are not declared,
/// so they are never held, logged or written anywhere by this adapter.
#[derive(Debug, Deserialize)]
pub(crate) struct Account {
    pub cash: Option<Decimal>,
    pub equity: Option<Decimal>,
    pub last_equity: Option<Decimal>,
    pub buying_power: Option<Decimal>,
    pub options_buying_power: Option<Decimal>,
}

/// `GET /v2/assets/{symbol}`: what this client reads of it.
#[derive(Debug, Deserialize)]
pub(crate) struct Asset {
    pub symbol: Option<String>,
    pub shortable: Option<bool>,
    pub easy_to_borrow: Option<bool>,
}

/// One entry of `GET /v2/positions`.
#[derive(Debug, Deserialize)]
pub(crate) struct Position {
    /// A stock symbol or an OCC option symbol.
    pub symbol: Option<String>,
    /// `us_equity` or `us_option`.
    pub asset_class: Option<String>,
    /// Shares or contracts. Its sign is not relied on: `side` gives it.
    pub qty: Option<Decimal>,
    /// `long` or `short`.
    pub side: Option<String>,
    pub avg_entry_price: Option<Decimal>,
}

/// `GET /v2/stocks/{symbol}/snapshot`. Only the latest trade is used.
#[derive(Debug, Deserialize)]
pub(crate) struct StockSnapshot {
    #[serde(rename = "latestTrade")]
    pub latest_trade: Option<LatestTrade>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LatestTrade {
    pub p: Option<Decimal>,
    /// RFC 3339, nanosecond precision, UTC.
    pub t: Option<String>,
}
