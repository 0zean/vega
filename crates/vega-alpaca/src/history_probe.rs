//! The M10-07 probe: what do Alpaca's daily bars, corporate actions and
//! asset record really look like, and are daily bars split-adjusted when
//! the request does not say?
//!
//! It asks for one symbol's daily bars twice over the same days, once with
//! `adjustment=raw` and once without the parameter, and for its splits and
//! its asset record. Every call is a read. The example
//! `record_history` saves what came back; this module holds everything
//! that can be checked without the network.
//!
//! This is a probe, not the history path. M10-02 fetches history and never
//! builds on this module.

use serde_json::{Value, json};
use vega_app::ports::AssetRecord;
use vega_domain::{Bar, Decimal, NaiveDate, Split, Symbol};

use crate::Credentials;
use crate::http::Transport;
use crate::record::{self, Recorded, Suspect};
use crate::rest::{RestClient, RestError};

/// What the four calls returned, each on its own: one failing does not
/// stop the others.
#[derive(Debug)]
pub struct Fetched {
    /// Bars asked for with `adjustment=raw`.
    pub raw: Result<Vec<Bar>, RestError>,
    /// Bars asked for without the `adjustment` parameter.
    pub unasked: Result<Vec<Bar>, RestError>,
    pub splits: Result<Vec<Split>, RestError>,
    pub asset: Result<AssetRecord, RestError>,
}

impl Fetched {
    /// Each failed call, named.
    pub fn errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut note = |name: &str, error: Option<&RestError>| {
            if let Some(e) = error {
                errors.push(format!("{name}: {e}"));
            }
        };
        note("bars, adjustment=raw", self.raw.as_ref().err());
        note("bars, no adjustment", self.unasked.as_ref().err());
        note("corporate actions", self.splits.as_ref().err());
        note("asset", self.asset.as_ref().err());
        errors
    }
}

/// Makes the probe's four calls for `symbol` over `from` to `to`.
pub async fn fetch<T: Transport>(
    client: &RestClient<T>,
    symbol: &Symbol,
    from: NaiveDate,
    to: NaiveDate,
) -> Fetched {
    Fetched {
        raw: client.daily_bars(symbol, from, to).await,
        unasked: client.daily_bars_unasked(symbol, from, to).await,
        splits: client.splits(symbol, from, to).await,
        asset: client.asset(symbol).await,
    }
}

/// Pages saved of each paged call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pages {
    pub raw: u32,
    pub unasked: u32,
    pub actions: u32,
}

/// The start of every file the probe saves for `symbol`. It does not begin
/// with the symbol, so the M1-10 recorder, which clears `{symbol}_*.json`,
/// leaves these alone.
pub fn file_prefix(symbol: &Symbol) -> String {
    format!("history_{symbol}_")
}

/// The file a recorded response is saved as, or `None` for one not kept.
pub fn file_name(recorded: &Recorded, symbol: &Symbol, pages: &mut Pages) -> Option<String> {
    let prefix = file_prefix(symbol);
    let path = recorded.url.path();
    if path == format!("/v2/stocks/{symbol}/bars") {
        let adjustment = recorded
            .url
            .query_pairs()
            .find(|(name, _)| name == "adjustment")
            .map(|(_, value)| value.into_owned());
        match adjustment.as_deref() {
            Some("raw") => {
                pages.raw += 1;
                Some(format!("{prefix}bars_raw_{}.json", pages.raw))
            }
            None => {
                pages.unasked += 1;
                Some(format!("{prefix}bars_unasked_{}.json", pages.unasked))
            }
            Some(_) => None,
        }
    } else if path == "/v1/corporate-actions" {
        pages.actions += 1;
        Some(format!("{prefix}corporate_actions_{}.json", pages.actions))
    } else if path == format!("/v2/assets/{symbol}") {
        Some(format!("{prefix}asset.json"))
    } else {
        None
    }
}

/// Members that hold a CUSIP. A CUSIP names a security, not an account,
/// but one made only of digits looks like an account number to the scan,
/// and the M1-10 tests scan every recorded file. Such a CUSIP is replaced
/// with [`CUSIP_PLACEHOLDER`]; no mapping reads it.
const CUSIP_MEMBERS: &[&str] = &["cusip", "old_cusip", "new_cusip"];

/// What a CUSIP the scan flags is replaced with.
pub const CUSIP_PLACEHOLDER: &str = "CUSIP";

fn is_cusip(pointer: &str) -> bool {
    pointer
        .rsplit('/')
        .next()
        .is_some_and(|member| CUSIP_MEMBERS.contains(&member))
}

/// The files to write, as name and body, and the problems found. A
/// response that failed is not kept. Neither is a body that holds either
/// key, that is not JSON, or that the M1-10 scan flags anywhere but a
/// CUSIP; each of those is a problem, named by file and never by value.
/// A body is kept as sent, unless a CUSIP in it had to be replaced.
pub fn files(
    recorded: &[Recorded],
    symbol: &Symbol,
    keys: &Credentials,
) -> (Vec<(String, String)>, Pages, Vec<String>) {
    let mut pages = Pages::default();
    let mut kept = Vec::new();
    let mut problems = Vec::new();
    for r in recorded.iter().filter(|r| (200..300).contains(&r.status)) {
        let Some(name) = file_name(r, symbol, &mut pages) else {
            continue;
        };
        if r.body.contains(keys.key_id()) || r.body.contains(keys.secret_key()) {
            problems.push(format!("{name}: contains an API key, not saved"));
            continue;
        }
        let findings = match record::scan(&r.body) {
            Ok(findings) => findings,
            Err(e) => {
                problems.push(format!("{name}: not JSON, not saved: {e}"));
                continue;
            }
        };
        let (cusips, bad): (Vec<_>, Vec<_>) = findings
            .iter()
            .partition(|f| f.suspect == Suspect::AccountNumber && is_cusip(&f.pointer));
        if !bad.is_empty() {
            for f in bad {
                problems.push(format!(
                    "{name}: {:?} at {}, not saved",
                    f.suspect, f.pointer
                ));
            }
            continue;
        }
        let body = if cusips.is_empty() {
            r.body.clone()
        } else {
            // The scan parsed it, so it is JSON.
            let mut value: Value = serde_json::from_str(&r.body).expect("scanned JSON");
            for f in cusips {
                if let Some(member) = value.pointer_mut(&f.pointer) {
                    *member = Value::String(CUSIP_PLACEHOLDER.to_string());
                }
            }
            value.to_string()
        };
        kept.push((name, body));
    }
    (kept, pages, problems)
}

/// What the bars are when the request does not name an adjustment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultAdjustment {
    /// As traded: the same as `adjustment=raw` on every day before a split.
    Raw,
    /// On the basis after the splits: every day before a split is the raw
    /// price times the factors of the splits that follow it.
    SplitAdjusted,
    /// Neither on every day.
    Mixed,
    /// The days asked for cannot tell: no split among them with a bar
    /// before it, or the two requests returned no day in common there.
    Undetermined,
}

impl DefaultAdjustment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::SplitAdjusted => "split_adjusted",
            Self::Mixed => "mixed",
            Self::Undetermined => "undetermined",
        }
    }
}

/// The verdict, and the days it rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comparison {
    pub verdict: DefaultAdjustment,
    /// Days before a split that both requests returned.
    pub days: usize,
    /// Of those, the days whose unasked close is the raw close.
    pub as_raw: usize,
    /// Of those, the days whose unasked close is the split-adjusted close.
    pub as_adjusted: usize,
}

/// Within half a percent. A split moves a price by a factor of two at
/// least, and an adjusted price is rounded by far less than this.
fn close_to(a: Decimal, b: Decimal) -> bool {
    (a - b).abs() * Decimal::from(200) <= b.abs()
}

/// Compares the unasked bars with the raw ones on every day that comes
/// before a split.
pub fn compare(raw: &[Bar], unasked: &[Bar], splits: &[Split]) -> Comparison {
    let (mut days, mut as_raw, mut as_adjusted) = (0, 0, 0);
    for bar in raw {
        let factor: Decimal = splits
            .iter()
            .filter(|s| s.ex_date() > bar.date)
            .map(Split::price_factor)
            .product();
        if factor == Decimal::ONE {
            continue;
        }
        let Some(other) = unasked.iter().find(|b| b.date == bar.date) else {
            continue;
        };
        days += 1;
        let (close, sent) = (bar.close.value(), other.close.value());
        if close_to(sent, close) {
            as_raw += 1;
        } else if close_to(sent, close * factor) {
            as_adjusted += 1;
        }
    }
    let verdict = if days == 0 {
        DefaultAdjustment::Undetermined
    } else if as_raw == days {
        DefaultAdjustment::Raw
    } else if as_adjusted == days {
        DefaultAdjustment::SplitAdjusted
    } else {
        DefaultAdjustment::Mixed
    };
    Comparison {
        verdict,
        days,
        as_raw,
        as_adjusted,
    }
}

/// One split against the raw bars around it: the last close before the
/// ex-date and the first close from it. As traded, the second over the
/// first is near the split's price factor; that is what M10-02's mapping
/// of `ex_date`, `old_rate` and `new_rate` assumes.
fn split_line(split: &Split, raw: &[Bar]) -> Value {
    let before = raw.iter().rfind(|b| b.date < split.ex_date());
    let from = raw.iter().find(|b| b.date >= split.ex_date());
    let ratio = match (before, from) {
        (Some(b), Some(f)) if !b.close.value().is_zero() => {
            Some((f.close.value() / b.close.value()).round_dp(4))
        }
        _ => None,
    };
    json!({
        "ex_date": split.ex_date().to_string(),
        "old_rate": split.old_rate().to_string(),
        "new_rate": split.new_rate().to_string(),
        "price_factor": split.price_factor().round_dp(4).to_string(),
        "raw_close_before": before.map(|b| b.close.value().to_string()),
        "raw_close_from": from.map(|b| b.close.value().to_string()),
        "raw_close_ratio": ratio.map(|r| r.to_string()),
    })
}

/// What the plan's change log records: the counts, each split against the
/// raw bars, the asset's two flags, and whether unasked bars are adjusted.
pub fn summary(
    symbol: &Symbol,
    from: NaiveDate,
    to: NaiveDate,
    stock_feed: &str,
    fetched: &Fetched,
    pages: Pages,
) -> Value {
    let raw = fetched.raw.as_deref().ok();
    let unasked = fetched.unasked.as_deref().ok();
    let splits = fetched.splits.as_deref().ok();
    let comparison = match (raw, unasked, splits) {
        (Some(raw), Some(unasked), Some(splits)) => Some(compare(raw, unasked, splits)),
        _ => None,
    };
    json!({
        "symbol": symbol.to_string(),
        "from": from.to_string(),
        "to": to.to_string(),
        "stock_feed": stock_feed,
        "raw_bar_pages": pages.raw,
        "unasked_bar_pages": pages.unasked,
        "corporate_action_pages": pages.actions,
        "raw_bars": raw.map(<[Bar]>::len),
        "unasked_bars": unasked.map(<[Bar]>::len),
        "first_bar": raw.and_then(<[Bar]>::first).map(|b| b.date.to_string()),
        "last_bar": raw.and_then(<[Bar]>::last).map(|b| b.date.to_string()),
        "splits": splits.map(|splits| {
            splits
                .iter()
                .map(|s| split_line(s, raw.unwrap_or_default()))
                .collect::<Vec<_>>()
        }),
        "bars_without_adjustment_parameter": comparison.map(|c| c.verdict.as_str()),
        "days_before_a_split_compared": comparison.map(|c| c.days),
        "days_matching_raw": comparison.map(|c| c.as_raw),
        "days_matching_split_adjusted": comparison.map(|c| c.as_adjusted),
        "asset": fetched.asset.as_ref().ok().map(|a| json!({
            "shortable": a.shortable,
            "easy_to_borrow": a.easy_to_borrow,
        })),
        "errors": fetched.errors(),
    })
}
