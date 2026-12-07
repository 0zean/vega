//! Python bindings: the same `analyze` the desktop screen runs, for research
//! notebooks (docs/DESIGN.md section 3, "Research"), so research and the
//! screen share one pricing path.
//!
//! The boundary is JSON. Python's `vega.analyze(request)` turns a dict into
//! JSON, [`analyze_json`] reads it into a strategy, a chain and an
//! `AnalysisRequest`, runs `vega_app::analysis::analyze`, and hands back
//! the `Analysis` as JSON, which Python reads into a dict. The request:
//!
//! ```json
//! {
//!   "underlying": "TEST",
//!   "as_of": "2026-11-18T21:00:00Z",
//!   "spot": "100",
//!   "legs": [{"expiry": "2026-12-18", "strike": "90", "right": "put", "quantity": 1}],
//!   "entry_cost": "-150",
//!   "vol": 0.2, "rate": 0.0, "carry_yield": 0.0,
//!   "quotes": [{"expiry": "2026-12-18", "strike": "90", "right": "put", "bid": "0.10", "ask": "0.12"}],
//!   "distribution": "l0"
//! }
//! ```
//!
//! `entry_cost` is dollars paid (negative for a credit), or `"mid"` to
//! price the entry at the quotes' mids. `quotes` and `distribution` may be
//! left out: with no quotes the chain holds the spot alone, so models that
//! read the chain's own surface (L1) report themselves unavailable.
//!
//! The Python module itself, `vega._vega`, is compiled only with the
//! `python` feature, which maturin turns on; without it the crate builds
//! and tests with no Python present.

use serde::Deserialize;
use vega_app::analysis::{
    AnalysisRequest, Distribution, Entry, MarketParams, ModelChoice, analyze,
};
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Expiry, Leg, Money, NaiveDate, Price, Quantity,
    Quote, Right, Strategy, Strike, Symbol, TimeDelta, Timestamp,
};

/// Quotes older than this at the chain's as-of are not used, as on screen.
const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    underlying: String,
    as_of: Timestamp,
    spot: Decimal,
    legs: Vec<LegSpec>,
    entry_cost: EntrySpec,
    vol: f64,
    rate: f64,
    carry_yield: f64,
    #[serde(default)]
    quotes: Vec<QuoteSpec>,
    #[serde(default)]
    distribution: Option<DistributionSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegSpec {
    expiry: NaiveDate,
    strike: Decimal,
    right: Right,
    quantity: i32,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum EntrySpec {
    Mid(MidSpec),
    Cost(Decimal),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MidSpec {
    Mid,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuoteSpec {
    expiry: NaiveDate,
    strike: Decimal,
    right: Right,
    bid: Decimal,
    ask: Decimal,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DistributionSpec {
    L0,
    L1,
    L2,
}

/// Runs the analysis a JSON request describes and returns the `Analysis`
/// as JSON. The error is a sentence saying what is wrong.
pub fn analyze_json(request: &str) -> Result<String, String> {
    let request: Request =
        serde_json::from_str(request).map_err(|e| format!("the request is malformed: {e}"))?;
    let symbol = Symbol::parse(&request.underlying).map_err(|e| e.to_string())?;
    let contract = |expiry: NaiveDate, strike: Decimal, right: Right| -> Result<Contract, String> {
        let strike = Strike::new(strike).map_err(|e| e.to_string())?;
        Ok(Contract::standard(
            symbol.clone(),
            Expiry::new(expiry),
            strike,
            right,
        ))
    };
    let legs = request
        .legs
        .iter()
        .map(|leg| {
            let quantity = Quantity::new(leg.quantity).map_err(|e| e.to_string())?;
            Ok(Leg::option(
                contract(leg.expiry, leg.strike, leg.right)?,
                quantity,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let strategy = Strategy::new(legs).map_err(|e| e.to_string())?;
    let entries = request
        .quotes
        .iter()
        .map(|q| {
            Ok(ChainEntry {
                contract: contract(q.expiry, q.strike, q.right)?,
                quote: Quote::new(q.bid, q.ask, request.as_of).map_err(|e| e.to_string())?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let spot = Price::new(request.spot).map_err(|e| e.to_string())?;
    let chain =
        ChainSnapshot::new(symbol, request.as_of, spot, entries).map_err(|e| e.to_string())?;

    let entry = match request.entry_cost {
        EntrySpec::Mid(MidSpec::Mid) => Entry::Mid,
        EntrySpec::Cost(cost) => Entry::Cost(Money::new(cost)),
    };
    let distribution = match request.distribution.unwrap_or(DistributionSpec::L0) {
        DistributionSpec::L0 => Distribution::L0,
        DistributionSpec::L1 => Distribution::L1,
        DistributionSpec::L2 => Distribution::L2,
    };
    let analysis_request = AnalysisRequest {
        strategy,
        entry,
        market: MarketParams {
            vol: request.vol,
            rate: request.rate,
            carry_yield: request.carry_yield,
        },
        stale_after: STALE_AFTER,
        evaluate_on: None,
        model: ModelChoice {
            distribution,
            ..ModelChoice::default()
        },
        market_model: None,
        history: vega_domain::Stat::unavailable(vega_app::analysis::NO_HISTORY),
        etp: vega_domain::Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    };
    let analysis = analyze(&analysis_request, &chain, request.as_of).map_err(|e| e.to_string())?;
    serde_json::to_string(&analysis).map_err(|e| e.to_string())
}

#[cfg(feature = "python")]
mod python {
    use pyo3::exceptions::PyValueError;
    use pyo3::prelude::*;

    /// The analysis a JSON request describes, as JSON.
    #[pyfunction]
    fn analyze_json(request: &str) -> PyResult<String> {
        crate::analyze_json(request).map_err(PyValueError::new_err)
    }

    #[pymodule]
    fn _vega(module: &Bound<'_, PyModule>) -> PyResult<()> {
        module.add_function(wrap_pyfunction!(analyze_json, module)?)?;
        module.add("__version__", env!("CARGO_PKG_VERSION"))?;
        Ok(())
    }
}
