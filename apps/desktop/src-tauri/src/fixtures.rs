//! Offline market data: the synthetic chains under `fixtures/chains/`,
//! compiled into the binary, and the strategies offered on each.
//!
//! This stands in for the Alpaca adapter until M1 and keeps the shell usable
//! with no network or keys.

use std::collections::BTreeMap;

use serde::Deserialize;
use vega_analytics::templates::{DefaultError, Direction, RatioLeg, Template, TemplateKind};
use vega_app::analysis::{Entry, MarketParams};
use vega_app::ports::{ChainSource, PortError};
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Expiry, Money, OccSymbol, Price, Quote, Right,
    Strike, Symbol, Timestamp,
};

/// The fields of a synthetic chain file the shell uses.
#[derive(Deserialize)]
struct ChainFile {
    underlying: Symbol,
    as_of: Timestamp,
    spot: Decimal,
    model: ModelFile,
    contracts: Vec<ContractRow>,
}

#[derive(Deserialize)]
struct ModelFile {
    rate: f64,
    carry_yield: f64,
    volatility: f64,
}

#[derive(Deserialize)]
struct ContractRow {
    symbol: OccSymbol,
    bid: Decimal,
    ask: Decimal,
}

/// A strategy offered on a fixture, with how its entry cost is set.
#[derive(Debug, Clone)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub template: Template,
    pub entry: Entry,
}

/// One offline market: a chain, the model it was priced with, and presets.
#[derive(Debug, Clone)]
pub struct Fixture {
    pub id: &'static str,
    pub chain: ChainSnapshot,
    pub market: MarketParams,
    pub presets: Vec<Preset>,
}

impl Fixture {
    /// The strategy `id` names: one of this fixture's own, with its stated
    /// entry, or one of the six templates with its defaults on this chain,
    /// entered at mid. `None` for a name that is neither, or a template
    /// that has no default here.
    pub fn preset(&self, id: &str) -> Option<Preset> {
        if let Some(stated) = self.presets.iter().find(|p| p.id == id) {
            return Some(stated.clone());
        }
        let kind = TemplateKind::from_id(id)?;
        Some(Preset {
            id: kind.id(),
            label: kind.label(),
            template: self.default_template(kind).ok()?,
            entry: Entry::Mid,
        })
    }

    /// Why `kind` has no default on this chain; `None` when it has one and
    /// every contract of it is listed.
    pub fn template_reason(&self, kind: TemplateKind) -> Option<String> {
        match self.default_template(kind) {
            Err(e) => Some(e.to_string()),
            Ok(template) => template.build(&self.chain).err().map(|e| e.to_string()),
        }
    }

    /// `kind` with its defaults on this chain, its σ lines drawn on the
    /// fixture's stated vol, rate and carry.
    pub fn default_template(&self, kind: TemplateKind) -> Result<Template, DefaultError> {
        crate::templates::default_template(&self.chain, kind, |_| Some(self.market))
    }
}

fn parse_chain(text: &str) -> (ChainSnapshot, MarketParams) {
    let file: ChainFile = serde_json::from_str(text).expect("embedded fixture chains are valid");
    let entries: Vec<ChainEntry> = file
        .contracts
        .into_iter()
        .map(|row| ChainEntry {
            contract: Contract::standard(
                file.underlying.clone(),
                row.symbol.expiry(),
                row.symbol.strike(),
                row.symbol.right(),
            ),
            quote: Quote::new(row.bid, row.ask, file.as_of)
                .expect("fixture quotes are non-negative"),
        })
        .collect();
    let spot = Price::new(file.spot).expect("fixture spot is non-negative");
    let chain = ChainSnapshot::new(file.underlying, file.as_of, spot, entries)
        .expect("embedded fixture chains are valid");
    let market = MarketParams {
        vol: file.model.volatility,
        rate: file.model.rate,
        carry_yield: file.model.carry_yield,
    };
    (chain, market)
}

fn strike(value: i64) -> Strike {
    Strike::new(Decimal::from(value)).expect("preset strikes are valid")
}

fn money(cents: i64) -> Money {
    Money::new(Decimal::new(cents, 2))
}

/// The `TEST` market behind F1 and F2 (docs/PLAN.md, "Shared fixtures").
fn test_fixture() -> Fixture {
    let (chain, market) = parse_chain(include_str!(
        "../../../../fixtures/chains/test_synthetic.json"
    ));
    let expiry = Expiry::from_ymd(2026, 12, 18).expect("a valid date");
    let presets = vec![
        Preset {
            id: "iron_condor",
            label: "Iron condor",
            template: Template::IronCondor {
                expiry,
                long_put: strike(90),
                short_put: strike(95),
                short_call: strike(105),
                long_call: strike(110),
            },
            // F1: entered for a 1.50 credit.
            entry: Entry::Cost(money(-15_000)),
        },
        Preset {
            id: "straddle",
            label: "Long straddle",
            template: Template::Straddle {
                expiry,
                strike: strike(100),
                direction: Direction::Long,
            },
            // F2: entered for an 8.00 debit.
            entry: Entry::Cost(money(80_000)),
        },
    ];
    Fixture {
        id: "test",
        chain,
        market,
        presets,
    }
}

/// The `UVXY` market behind F3 and F4.
fn uvxy_fixture() -> Fixture {
    let (chain, market) = parse_chain(include_str!(
        "../../../../fixtures/chains/uvxy_synthetic.json"
    ));
    let dec = Expiry::from_ymd(2026, 12, 18).expect("a valid date");
    let jan = Expiry::from_ymd(2027, 1, 15).expect("a valid date");
    Fixture {
        id: "uvxy",
        chain,
        market,
        presets: vec![Preset {
            id: "calendar_back_ratio",
            label: "Calendar back ratio 2:3",
            template: Template::CalendarBackRatio {
                right: Right::Call,
                short: RatioLeg {
                    expiry: dec,
                    strike: strike(25),
                    contracts: 2,
                },
                long: RatioLeg {
                    expiry: jan,
                    strike: strike(30),
                    contracts: 3,
                },
            },
            // F4: the unrounded model value on F3's parameters.
            entry: Entry::Cost(Money::new(Decimal::new(113_853_768_501_257, 12))),
        }],
    }
}

/// Every offline market, by id.
#[derive(Debug, Clone)]
pub struct Fixtures(BTreeMap<&'static str, Fixture>);

impl Fixtures {
    pub fn load() -> Self {
        Self(
            [test_fixture(), uvxy_fixture()]
                .into_iter()
                .map(|f| (f.id, f))
                .collect(),
        )
    }

    /// Every fixture, by id.
    pub fn iter(&self) -> impl Iterator<Item = &Fixture> {
        self.0.values()
    }

    pub fn get(&self, id: &str) -> Option<&Fixture> {
        self.0.get(id)
    }
}

impl ChainSource for Fixtures {
    async fn chain(
        &self,
        underlying: &Symbol,
        _expiries: &[Expiry],
    ) -> Result<ChainSnapshot, PortError> {
        self.0
            .values()
            .find(|f| f.chain.underlying() == underlying)
            .map(|f| f.chain.clone())
            .ok_or_else(|| PortError::new(format!("no offline chain for {underlying}")))
    }
}
