//! Alpaca payloads mapped into domain types.
//!
//! Each function takes the raw JSON body of one response and returns domain
//! values or a [`MappingError`] naming the field at fault, by its path in the
//! payload (`snapshots.UVXY261218C00025000.latestQuote.bp`). One bad record
//! fails its whole page: a chain with a silently missing contract is worse
//! than no chain. The exception is a record whose option symbol cannot be
//! parsed, which cannot be named as a contract at all; it is skipped and
//! counted in [`MappingReport::skipped`].

use std::collections::HashMap;
use std::str::FromStr;

use serde::de::DeserializeOwned;
use vega_app::chain::{ChainListing, ListedEntry};
use vega_app::ports::{AssetRecord, Balances, HeldInstrument, NOT_REPORTED, PositionLeg};
use vega_app::reconcile::{Activity, ActivityKind};
use vega_domain::{
    Bar, Contract, Decimal, Deliverable, ExerciseStyle, Expiry, Money, Multiplier, NaiveDate,
    OccSymbol, Price, Quote, Right, Split, Stat, Strike, Symbol, Timestamp, market_date,
};

use crate::dto;

/// What is wrong with a field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("is missing")]
    Missing,
    #[error("is invalid: {0}")]
    Invalid(String),
    /// The body is not JSON, or a value has the wrong JSON type. serde does
    /// not say which field, so the error's field is `payload` and the
    /// message carries the line and column.
    #[error("is malformed: {0}")]
    Malformed(String),
}

/// A payload that cannot be mapped, and the field responsible.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{field}` {problem}")]
pub struct MappingError {
    /// Path of the field in the payload, using Alpaca's own field names.
    pub field: String,
    pub problem: Problem,
}

impl MappingError {
    fn missing(field: String) -> Self {
        Self {
            field,
            problem: Problem::Missing,
        }
    }

    fn invalid(field: String, why: impl Into<String>) -> Self {
        Self {
            field,
            problem: Problem::Invalid(why.into()),
        }
    }
}

/// What a mapping left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MappingReport {
    /// Records skipped because their option symbol could not be parsed.
    pub skipped: usize,
}

/// One mapped page of a paged endpoint.
#[derive(Debug, Clone, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub report: MappingReport,
    /// Present when another page follows.
    pub next_page_token: Option<String>,
}

/// Greeks as Alpaca computes them (Black-Scholes), in Alpaca's units. They
/// are a cross-check on our own, never an input to them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VendorGreeks {
    pub delta: f64,
    pub gamma: f64,
    pub theta: f64,
    pub vega: f64,
    pub rho: f64,
}

/// One contract's market snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionSnapshot {
    pub symbol: OccSymbol,
    pub quote: Quote,
    /// Alpaca's implied volatility, absent when it has none.
    pub implied_volatility: Option<f64>,
    pub greeks: Option<VendorGreeks>,
}

/// A listed contract and the symbol it trades under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedContract {
    pub symbol: OccSymbol,
    pub contract: Contract,
}

/// The account figures the platform shows, as Alpaca reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountFigures {
    pub cash: Money,
    pub equity: Money,
    /// Equity at the previous close.
    pub last_equity: Money,
    pub buying_power: Money,
    /// Absent for accounts not approved for options.
    pub options_buying_power: Option<Money>,
}

/// Maps a page of `GET /v1beta1/options/snapshots/{underlying}`. Items come
/// in symbol order.
pub fn snapshots_page(json: &str) -> Result<Page<OptionSnapshot>, MappingError> {
    let page: dto::SnapshotsPage = decode(json)?;
    let snapshots = required(page.snapshots, || "snapshots".to_string())?;

    let mut items = Vec::with_capacity(snapshots.len());
    let mut report = MappingReport::default();
    for (symbol, snapshot) in snapshots {
        let Ok(occ) = OccSymbol::parse(&symbol) else {
            report.skipped += 1;
            continue;
        };
        items.push(snapshot_of(occ, snapshot, &format!("snapshots.{symbol}"))?);
    }
    Ok(Page {
        items,
        report,
        next_page_token: page.next_page_token,
    })
}

fn snapshot_of(
    symbol: OccSymbol,
    snapshot: dto::Snapshot,
    path: &str,
) -> Result<OptionSnapshot, MappingError> {
    let at = |field: &str| format!("{path}.{field}");
    let quote = required(snapshot.latest_quote, || at("latestQuote"))?;
    let bid = required(quote.bp, || at("latestQuote.bp"))?;
    let ask = required(quote.ap, || at("latestQuote.ap"))?;
    let time = required(quote.t, || at("latestQuote.t"))?;

    for (value, field) in [(bid, "latestQuote.bp"), (ask, "latestQuote.ap")] {
        if value < Decimal::ZERO {
            return Err(MappingError::invalid(
                at(field),
                format!("{value} is negative"),
            ));
        }
    }
    let time = Timestamp::from_str(&time).map_err(|_| {
        MappingError::invalid(
            at("latestQuote.t"),
            format!("`{time}` is not an RFC 3339 time"),
        )
    })?;
    let quote = Quote::new(bid, ask, time).expect("both prices were checked non-negative");

    let greeks = match snapshot.greeks {
        None => None,
        Some(g) => Some(VendorGreeks {
            delta: required(g.delta, || at("greeks.delta"))?,
            gamma: required(g.gamma, || at("greeks.gamma"))?,
            theta: required(g.theta, || at("greeks.theta"))?,
            vega: required(g.vega, || at("greeks.vega"))?,
            rho: required(g.rho, || at("greeks.rho"))?,
        }),
    };

    Ok(OptionSnapshot {
        symbol,
        quote,
        implied_volatility: snapshot.implied_volatility,
        greeks,
    })
}

/// Maps a page of `GET /v2/options/contracts` fetched with
/// `show_deliverables=true`. Items keep the page's order.
pub fn contracts_page(json: &str) -> Result<Page<ListedContract>, MappingError> {
    let page: dto::ContractsPage = decode(json)?;
    let contracts = required(page.option_contracts, || "option_contracts".to_string())?;

    let mut items = Vec::with_capacity(contracts.len());
    let mut report = MappingReport::default();
    for (index, contract) in contracts.into_iter().enumerate() {
        let path = format!("option_contracts[{index}]");
        let symbol = required(contract.symbol.as_deref(), || format!("{path}.symbol"))?;
        let Ok(occ) = OccSymbol::parse(symbol) else {
            report.skipped += 1;
            continue;
        };
        items.push(contract_of(occ, contract, &path)?);
    }
    Ok(Page {
        items,
        report,
        next_page_token: page.next_page_token,
    })
}

fn contract_of(
    symbol: OccSymbol,
    contract: dto::OptionContract,
    path: &str,
) -> Result<ListedContract, MappingError> {
    let at = |field: &str| format!("{path}.{field}");

    let underlying = required(contract.underlying_symbol, || at("underlying_symbol"))?;
    let underlying = Symbol::parse(&underlying)
        .map_err(|e| MappingError::invalid(at("underlying_symbol"), e.to_string()))?;

    let expiry = required(contract.expiration_date, || at("expiration_date"))?;
    let expiry = NaiveDate::from_str(&expiry).map(Expiry::new).map_err(|_| {
        MappingError::invalid(
            at("expiration_date"),
            format!("`{expiry}` is not YYYY-MM-DD"),
        )
    })?;

    let right = match required(contract.kind, || at("type"))?.as_str() {
        "call" => Right::Call,
        "put" => Right::Put,
        other => {
            return Err(MappingError::invalid(
                at("type"),
                format!("`{other}` is neither `call` nor `put`"),
            ));
        }
    };

    let style = match required(contract.style, || at("style"))?.as_str() {
        "american" => ExerciseStyle::American,
        "european" => ExerciseStyle::European,
        other => {
            return Err(MappingError::invalid(
                at("style"),
                format!("`{other}` is neither `american` nor `european`"),
            ));
        }
    };

    let strike = required(contract.strike_price, || at("strike_price"))?;
    let strike = Strike::new(strike)
        .map_err(|e| MappingError::invalid(at("strike_price"), e.to_string()))?;

    let multiplier = required(contract.multiplier, || at("multiplier"))?;
    let multiplier = whole(multiplier)
        .and_then(|n| Multiplier::new(n).ok())
        .ok_or_else(|| {
            MappingError::invalid(
                at("multiplier"),
                format!("{multiplier} is not a positive whole number"),
            )
        })?;

    let deliverables = required(contract.deliverables, || at("deliverables"))?;

    // The symbol and the fields describe the same contract twice; if they
    // disagree, neither can be trusted.
    if (symbol.expiry(), symbol.right(), symbol.strike()) != (expiry, right, strike) {
        return Err(MappingError::invalid(
            at("symbol"),
            format!("`{symbol}` disagrees with the expiry, type or strike fields"),
        ));
    }

    let deliverable = deliverable_of(&deliverables, &underlying);
    Ok(ListedContract {
        symbol,
        contract: Contract {
            underlying,
            expiry,
            strike,
            right,
            style,
            multiplier,
            deliverable,
        },
    })
}

/// Standard means exactly one deliverable, and it is 100 shares of the
/// underlying. Everything else, including an empty list or a deliverable
/// with fields missing, is non-standard: such a contract is hidden by
/// default, which is the safe way to be wrong.
fn deliverable_of(items: &[dto::DeliverableItem], underlying: &Symbol) -> Deliverable {
    let hundred_shares_of_underlying = |item: &dto::DeliverableItem| {
        item.kind.as_deref() == Some("equity")
            && item
                .symbol
                .as_deref()
                .and_then(|s| Symbol::parse(s).ok())
                .as_ref()
                == Some(underlying)
            && item.amount == Some(Decimal::ONE_HUNDRED)
    };
    match items {
        [only] if hundred_shares_of_underlying(only) => Deliverable::Standard,
        _ => Deliverable::NonStandard,
    }
}

/// The underlying's last trade: the spot a live chain is drawn around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnderlyingTrade {
    pub price: Price,
    pub at: Timestamp,
}

/// Maps `GET /v2/stocks/{symbol}/snapshot` to its latest trade.
pub fn stock_snapshot(json: &str) -> Result<UnderlyingTrade, MappingError> {
    let snapshot: dto::StockSnapshot = decode(json)?;
    let trade = required(snapshot.latest_trade, || "latestTrade".to_string())?;
    let price = required(trade.p, || "latestTrade.p".to_string())?;
    let price = Price::new(price).map_err(|_| {
        MappingError::invalid("latestTrade.p".into(), format!("{price} is negative"))
    })?;
    let time = required(trade.t, || "latestTrade.t".to_string())?;
    let at = Timestamp::from_str(&time).map_err(|_| {
        MappingError::invalid(
            "latestTrade.t".into(),
            format!("`{time}` is not an RFC 3339 time"),
        )
    })?;
    Ok(UnderlyingTrade { price, at })
}

/// Maps a page of `GET /v2/stocks/{symbol}/bars` at `timeframe=1Day` to
/// daily bars, in the order sent. A bar's day is its timestamp's date in
/// New York: Alpaca stamps a daily bar with midnight there, which is 04:00
/// or 05:00 UTC. A page with no bars is an empty page.
pub fn daily_bars_page(json: &str) -> Result<Page<Bar>, MappingError> {
    let page: dto::BarsPage = decode(json)?;
    let mut items = Vec::new();
    for (i, record) in page.bars.unwrap_or_default().into_iter().enumerate() {
        let path = |field: &str| format!("bars[{i}].{field}");
        let time = required(record.t, || path("t"))?;
        let at = Timestamp::from_str(&time).map_err(|_| {
            MappingError::invalid(path("t"), format!("`{time}` is not an RFC 3339 time"))
        })?;
        let price = |value: Option<Decimal>, field: &str| {
            let value = required(value, || path(field))?;
            Price::new(value)
                .map_err(|_| MappingError::invalid(path(field), format!("{value} is negative")))
        };
        let bar = Bar::new(
            market_date(at),
            price(record.o, "o")?,
            price(record.h, "h")?,
            price(record.l, "l")?,
            price(record.c, "c")?,
            required(record.v, || path("v"))?,
        )
        .map_err(|e| MappingError::invalid(format!("bars[{i}]"), e.to_string()))?;
        items.push(bar);
    }
    Ok(Page {
        items,
        report: MappingReport::default(),
        next_page_token: page.next_page_token,
    })
}

/// Maps a page of `GET /v1/corporate-actions` to its splits, reverse and
/// forward together, in ex-date order. Other action types are ignored.
pub fn corporate_action_splits(json: &str) -> Result<Page<Split>, MappingError> {
    let page: dto::CorporateActionsPage = decode(json)?;
    let actions = required(page.corporate_actions, || "corporate_actions".to_string())?;
    let mut items = Vec::new();
    for (kind, records) in [
        ("reverse_splits", actions.reverse_splits),
        ("forward_splits", actions.forward_splits),
    ] {
        for (i, record) in records.unwrap_or_default().into_iter().enumerate() {
            let path = |field: &str| format!("corporate_actions.{kind}[{i}].{field}");
            let symbol = required(record.symbol, || path("symbol"))?;
            let symbol = Symbol::parse(&symbol)
                .map_err(|e| MappingError::invalid(path("symbol"), e.to_string()))?;
            let ex_date = required(record.ex_date, || path("ex_date"))?;
            let ex_date = NaiveDate::parse_from_str(&ex_date, "%Y-%m-%d").map_err(|_| {
                MappingError::invalid(path("ex_date"), format!("`{ex_date}` is not a date"))
            })?;
            let old_rate = required(record.old_rate, || path("old_rate"))?;
            let new_rate = required(record.new_rate, || path("new_rate"))?;
            let split = Split::new(symbol, ex_date, old_rate, new_rate)
                .map_err(|e| MappingError::invalid(path("old_rate"), e.to_string()))?;
            items.push(split);
        }
    }
    items.sort_by_key(|s| (s.ex_date(), s.symbol().to_string()));
    Ok(Page {
        items,
        report: MappingReport::default(),
        next_page_token: page.next_page_token,
    })
}

/// What joining snapshots to contracts left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JoinReport {
    /// Snapshots with no listed contract: their terms are unknown.
    pub unlisted: usize,
    /// Listed contracts with no snapshot: they have no quote.
    pub unquoted: usize,
}

/// Joins a chain's snapshots to its listed contracts on the OCC symbol.
///
/// A snapshot says what a contract is quoted at, and the listing what it
/// delivers; a row needs both, so either without the other is left out and
/// counted. The listing's `as_of` is the latest quote's time, or the
/// trade's when there are no quotes: the underlying can trade after the
/// options close, and dating the chain by that trade would make every
/// option quote look old.
pub fn chain_listing(
    underlying: Symbol,
    spot: UnderlyingTrade,
    snapshots: Vec<OptionSnapshot>,
    contracts: Vec<ListedContract>,
) -> (ChainListing, JoinReport) {
    let mut terms: HashMap<OccSymbol, Contract> = contracts
        .into_iter()
        .map(|listed| (listed.symbol, listed.contract))
        .collect();
    let mut report = JoinReport::default();
    let mut entries = Vec::with_capacity(snapshots.len());
    for snapshot in snapshots {
        match terms.remove(&snapshot.symbol) {
            Some(contract) => entries.push(ListedEntry {
                symbol: snapshot.symbol,
                contract,
                quote: snapshot.quote,
            }),
            None => report.unlisted += 1,
        }
    }
    report.unquoted = terms.len();
    let as_of = entries
        .iter()
        .map(|e| e.quote.at())
        .max()
        .unwrap_or(spot.at);
    let listing = ChainListing {
        underlying,
        as_of,
        spot: spot.price,
        entries,
    };
    (listing, report)
}

/// Maps `GET /v2/account`.
pub fn account(json: &str) -> Result<AccountFigures, MappingError> {
    let account: dto::Account = decode(json)?;
    let money =
        |value: Option<Decimal>, field: &str| required(value, || field.to_string()).map(Money::new);
    Ok(AccountFigures {
        cash: money(account.cash, "cash")?,
        equity: money(account.equity, "equity")?,
        last_equity: money(account.last_equity, "last_equity")?,
        buying_power: money(account.buying_power, "buying_power")?,
        options_buying_power: account.options_buying_power.map(Money::new),
    })
}

/// Maps `GET /v2/positions`: every holding, in the payload's order.
///
/// The sign comes from `side`, and `qty`'s own sign is dropped, so the
/// result is the same whether Alpaca writes a short's quantity as `-2` or
/// `2`. Options are whole contracts; a fraction of a share is refused, since
/// nothing here can cover a call with it or close it in an option order.
pub fn positions(json: &str) -> Result<Vec<PositionLeg>, MappingError> {
    let records: Vec<dto::Position> = decode(json)?;
    records
        .into_iter()
        .enumerate()
        .map(|(i, record)| {
            let at = |field: &str| format!("[{i}].{field}");
            let symbol = required(record.symbol, || at("symbol"))?;
            let class = required(record.asset_class, || at("asset_class"))?;
            let instrument = match class.as_str() {
                "us_option" => HeldInstrument::Option(
                    OccSymbol::parse(&symbol)
                        .map_err(|e| MappingError::invalid(at("symbol"), e.to_string()))?,
                ),
                "us_equity" => HeldInstrument::Shares(
                    Symbol::parse(&symbol)
                        .map_err(|e| MappingError::invalid(at("symbol"), e.to_string()))?,
                ),
                other => {
                    return Err(MappingError::invalid(
                        at("asset_class"),
                        format!("`{other}` is neither us_equity nor us_option"),
                    ));
                }
            };
            let qty = required(record.qty, || at("qty"))?.abs();
            let size = if qty.fract() == Decimal::ZERO {
                i64::try_from(qty).ok().filter(|n| *n > 0)
            } else {
                None
            }
            .ok_or_else(|| {
                MappingError::invalid(
                    at("qty"),
                    format!("`{qty}` is not a whole, non-zero number"),
                )
            })?;
            let side = required(record.side, || at("side"))?;
            let quantity = match side.as_str() {
                "long" => size,
                "short" => -size,
                other => {
                    return Err(MappingError::invalid(
                        at("side"),
                        format!("`{other}` is neither long nor short"),
                    ));
                }
            };
            let entry = required(record.avg_entry_price, || at("avg_entry_price"))?;
            let average_entry = Price::new(entry)
                .map_err(|e| MappingError::invalid(at("avg_entry_price"), e.to_string()))?;
            Ok(PositionLeg {
                instrument,
                quantity,
                average_entry,
            })
        })
        .collect()
}

/// One page of account activities: the option events on it, and how many
/// entries were something else (fills, dividends, fees).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityPage {
    pub items: Vec<Activity>,
    pub other: usize,
    /// The id of the page's last entry, which Alpaca takes as the
    /// `page_token` for the next page.
    pub last_id: Option<String>,
}

/// `GET /v2/account/activities`: the option events (assignment, both
/// spellings of exercise, expiry, and their share trades).
pub fn activities_page(json: &str) -> Result<ActivityPage, MappingError> {
    let records: Vec<dto::ActivityRecord> = decode(json)?;
    let last_id = records.last().and_then(|r| r.id.clone());
    let mut items = Vec::new();
    let mut other = 0;
    for (i, record) in records.into_iter().enumerate() {
        let at = |field: &str| format!("[{i}].{field}");
        let code = required(record.activity_type, || at("activity_type"))?;
        let Some(kind) = ActivityKind::from_code(&code) else {
            other += 1;
            continue;
        };
        let date = required(record.date, || at("date"))?;
        let date = NaiveDate::from_str(&date).map_err(|_| {
            MappingError::invalid(at("date"), format!("`{date}` is not YYYY-MM-DD"))
        })?;
        items.push(Activity {
            id: required(record.id, || at("id"))?,
            kind,
            date,
            symbol: required(record.symbol, || at("symbol"))?,
            qty: required(record.qty, || at("qty"))?,
        });
    }
    Ok(ActivityPage {
        items,
        other,
        last_id,
    })
}

/// Maps `GET /v2/assets/{symbol}` to whether `symbol` can be borrowed and
/// sold short. A reply about another symbol, or one missing either flag,
/// is refused: an absent flag is not a "no".
pub fn asset(json: &str, symbol: &Symbol) -> Result<AssetRecord, MappingError> {
    let record: dto::Asset = decode(json)?;
    let named = required(record.symbol, || "symbol".to_string())?;
    if named != symbol.as_str() {
        return Err(MappingError::invalid(
            "symbol".to_string(),
            format!("the record is for `{named}`, not {symbol}"),
        ));
    }
    Ok(AssetRecord {
        shortable: required(record.shortable, || "shortable".to_string())?,
        easy_to_borrow: required(record.easy_to_borrow, || "easy_to_borrow".to_string())?,
    })
}

fn decode<T: DeserializeOwned>(json: &str) -> Result<T, MappingError> {
    serde_json::from_str(json).map_err(|e| MappingError {
        field: "payload".to_string(),
        problem: Problem::Malformed(e.to_string()),
    })
}

fn required<T>(value: Option<T>, field: impl FnOnce() -> String) -> Result<T, MappingError> {
    value.ok_or_else(|| MappingError::missing(field()))
}

/// The value as a `u32` if it is a whole number that fits.
fn whole(value: Decimal) -> Option<u32> {
    if value.fract() != Decimal::ZERO {
        return None;
    }
    u32::try_from(value).ok()
}

/// The account's figures as balances: net liquidation is Alpaca's equity,
/// and day P&L is equity less equity at the previous close, in decimals.
pub fn balances_of(figures: &AccountFigures) -> Balances {
    Balances {
        net_liquidation: figures.equity,
        day_pnl: figures.equity - figures.last_equity,
        cash: figures.cash,
        buying_power: figures.buying_power,
        options_buying_power: match figures.options_buying_power {
            Some(amount) => Stat::Value(amount),
            None => Stat::unavailable(NOT_REPORTED),
        },
    }
}
