//! Loaders for the generated files under `fixtures/`.
//!
//! These panic with a pointed message rather than return errors: a fixture
//! that will not load is a broken checkout, and a test cannot recover from it.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Deserialize;
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Expiry, OccSymbol, Price, Quote, Right, Strike,
    Symbol, Timestamp,
};

/// The `fixtures/` directory at the workspace root.
pub fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .canonicalize()
        .expect("fixtures/ exists at the workspace root; run `cargo xtask goldens`")
}

fn read(relative: &str) -> String {
    let path = fixtures_dir().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()))
}

/// The model a synthetic chain was priced with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModelParams {
    pub kind: String,
    pub rate: f64,
    pub carry_yield: f64,
    pub volatility: f64,
    pub day_count: String,
}

#[derive(Deserialize)]
struct ChainFile {
    underlying: Symbol,
    as_of: Timestamp,
    spot: Decimal,
    model: ModelParams,
    contracts: Vec<ContractRow>,
}

#[derive(Deserialize)]
struct ContractRow {
    symbol: OccSymbol,
    model_mid: Decimal,
    bid: Decimal,
    ask: Decimal,
}

/// A generated chain, with the exact model value behind each quote.
#[derive(Debug, Clone)]
pub struct SyntheticChain {
    pub snapshot: ChainSnapshot,
    pub model: ModelParams,
    model_mids: HashMap<(Expiry, Strike, Right), Price>,
}

impl SyntheticChain {
    /// The model value a contract's bid and ask were built around. This can
    /// differ from the quote's mid where the bid was floored at zero.
    pub fn model_mid(&self, expiry: Expiry, strike: Strike, right: Right) -> Option<Price> {
        self.model_mids.get(&(expiry, strike, right)).copied()
    }

    /// Every contract with its model value, in no particular order.
    pub fn model_mids(&self) -> impl Iterator<Item = ((Expiry, Strike, Right), Price)> + '_ {
        self.model_mids.iter().map(|(key, mid)| (*key, *mid))
    }
}

fn load_chain(relative: &str) -> SyntheticChain {
    let file: ChainFile = serde_json::from_str(&read(relative))
        .unwrap_or_else(|e| panic!("fixture {relative} is malformed: {e}"));

    let mut model_mids = HashMap::new();
    let mut entries = Vec::with_capacity(file.contracts.len());
    for row in file.contracts {
        let symbol = &row.symbol;
        assert_eq!(
            symbol.root(),
            &file.underlying,
            "{relative}: {symbol} is not on {}",
            file.underlying
        );
        let key = (symbol.expiry(), symbol.strike(), symbol.right());
        let mid = Price::new(row.model_mid).expect("model mids are non-negative");
        assert!(
            model_mids.insert(key, mid).is_none(),
            "{relative}: {symbol} appears twice"
        );
        entries.push(ChainEntry {
            contract: Contract::standard(file.underlying.clone(), key.0, key.1, key.2),
            quote: Quote::new(row.bid, row.ask, file.as_of).expect("quotes are non-negative"),
        });
    }

    let spot = Price::new(file.spot).expect("spot is non-negative");
    let snapshot = ChainSnapshot::new(file.underlying, file.as_of, spot, entries)
        .unwrap_or_else(|e| panic!("fixture {relative} is not a valid chain: {e}"));
    SyntheticChain {
        snapshot,
        model: file.model,
        model_mids,
    }
}

/// The chain behind fixtures F1 and F2: `TEST`, spot 100, flat vol 0.20,
/// one expiry 30 days out, strikes 80 to 120.
pub fn test_chain() -> SyntheticChain {
    load_chain("chains/test_synthetic.json")
}

/// Fixture F3: `UVXY`, spot 23.41, flat vol 1.00, expiries 21 and 49 days
/// out, strikes 10 to 50.
pub fn uvxy_chain() -> SyntheticChain {
    load_chain("chains/uvxy_synthetic.json")
}

/// Reference values computed independently of the Rust code.
#[derive(Debug, Clone)]
pub struct Anchors(serde_json::Value);

impl Anchors {
    /// The number at a dotted path such as `"f4.net_debit"`.
    pub fn number(&self, path: &str) -> f64 {
        self.at(path)
            .as_f64()
            .unwrap_or_else(|| panic!("anchor `{path}` is not a number"))
    }

    /// The list of numbers at a dotted path such as `"f4.breakevens.vol_1_00"`.
    pub fn numbers(&self, path: &str) -> Vec<f64> {
        self.at(path)
            .as_array()
            .unwrap_or_else(|| panic!("anchor `{path}` is not a list"))
            .iter()
            .map(|v| {
                v.as_f64()
                    .unwrap_or_else(|| panic!("anchor `{path}` holds a non-number"))
            })
            .collect()
    }

    /// The whole number at a dotted path.
    pub fn integer(&self, path: &str) -> u64 {
        self.at(path)
            .as_u64()
            .unwrap_or_else(|| panic!("anchor `{path}` is not a whole number"))
    }

    /// The doubles at a dotted path written as their IEEE bit patterns,
    /// for values that must survive the file exactly.
    pub fn bits(&self, path: &str) -> Vec<f64> {
        self.at(path)
            .as_array()
            .unwrap_or_else(|| panic!("anchor `{path}` is not a list"))
            .iter()
            .map(|v| {
                f64::from_bits(
                    v.as_u64()
                        .unwrap_or_else(|| panic!("anchor `{path}` holds a non-integer")),
                )
            })
            .collect()
    }

    /// The raw JSON at a dotted path, for anchors that are lists of records.
    pub fn value(&self, path: &str) -> &serde_json::Value {
        self.at(path)
    }

    fn at(&self, path: &str) -> &serde_json::Value {
        path.split('.').fold(&self.0, |value, key| {
            value
                .get(key)
                .unwrap_or_else(|| panic!("no anchor at `{path}` (missing `{key}`)"))
        })
    }
}

pub fn anchors() -> Anchors {
    let text = read("goldens/anchors.json");
    Anchors(serde_json::from_str(&text).expect("anchors.json is valid JSON"))
}
