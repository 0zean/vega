//! The adjustment explorer: a small, exhaustive set of ways to change a
//! position, each costed, risk-scored and ranked (docs/DESIGN.md
//! section 8.4).
//!
//! **Candidates**, in this order, each a trade against the position held:
//!
//! 1. Shares to bring adjusted delta to zero, the nearest whole number. A
//!    sale that leaves the account short is offered only when the name can
//!    be borrowed.
//! 2. Each short option rolled one listed strike down, then one up, same
//!    expiry and right, the whole leg.
//! 3. One more contract of each long option, then one fewer.
//! 4. Close half: half of every leg, rounded down.
//! 5. Close all.
//!
//! A candidate that M4-01's checks refuse, counting the longs it leaves in
//! place as cover (M4-08), is dropped: a roll that leaves a short bare is
//! never offered.
//!
//! **Cost.** Each option leg fills `fill` of the way from mid to its quoted
//! side: a purchase at mid + fill × half-spread, a sale at mid − fill ×
//! half-spread, exact in decimals. Shares fill the same way around spot with
//! a given half-spread, since the chain carries no stock quote. `cash` is
//! what the trade pays (negative when it receives); `friction` is what the
//! fill costs over mid, the dollars ranking divides by.
//!
//! **Risk** is the resulting position's profit and loss from its model value
//! now to the horizon, over terminal prices drawn lognormally from a fixed
//! seed, each path's draw the first normal of its own stream: CVaR at a
//! level and the variance. Ranking is by risk removed per dollar,
//! `(CVaR after − CVaR before) / friction`, CVaR being negative for a loss,
//! largest first.

use vega_domain::{
    ChainSnapshot, Decimal, Instrument, Intent, Leg, Money, NaiveDate, OrderDraft, Permissions,
    Quantity, Side, Strategy, Strike,
};
use vega_quant::paths::Normals;

use crate::multi_expiry::{MultiExpiryProfile, SurfaceMarket};
use crate::path_stats::Outcomes;
use crate::pricer::BlackScholes;

/// What a candidate does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Shares,
    RollDown,
    RollUp,
    AddLong,
    RemoveLong,
    CloseHalf,
    CloseAll,
}

/// One way to change the position.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub kind: Kind,
    /// What it does, in words: "Sell 10 UVXY", "Roll Dec18 25C to 24C".
    pub label: String,
    /// Each instrument traded, with its signed quantity (contracts or
    /// shares; positive bought).
    pub trades: Vec<(Instrument, i64)>,
    /// The position afterwards; `None` when nothing is left.
    pub result: Option<Strategy>,
    /// Dollars the trade pays at the fill, negative when it receives.
    pub cash: Decimal,
    /// Dollars the fill costs over mid: never negative.
    pub friction: Decimal,
}

/// What the generator needs.
#[derive(Debug, Clone)]
pub struct Inputs<'a> {
    pub position: &'a Strategy,
    pub chain: &'a ChainSnapshot,
    /// Adjusted delta now, in shares (M5-02).
    pub delta_shares: f64,
    /// Whether the underlying can be borrowed to sell short.
    pub borrowable: bool,
    pub permissions: Permissions,
    /// How far from mid toward the quoted side a fill lands, in half-spreads.
    pub fill: Decimal,
    /// The underlying's half-spread, in dollars.
    pub share_half_spread: Decimal,
}

/// Why a trade cannot be costed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdjustmentError {
    #[error("{0} is not quoted in the chain")]
    NotQuoted(String),
}

/// Every candidate that passes the order checks, in the order listed above.
pub fn candidates(inputs: &Inputs<'_>) -> Result<Vec<Candidate>, AdjustmentError> {
    let mut out = Vec::new();
    let position = inputs.position;
    let underlying = position.underlying().clone();
    let held = |instrument: &Instrument| -> i64 {
        position
            .legs()
            .iter()
            .filter(|l| l.instrument == *instrument)
            .map(|l| i64::from(l.quantity.get()))
            .sum()
    };

    // 1. Shares.
    let shares = -inputs.delta_shares.round() as i64;
    let stock = Instrument::Shares(underlying.clone());
    if shares != 0 && (inputs.borrowable || held(&stock) + shares >= 0) {
        let side = if shares > 0 { "Buy" } else { "Sell" };
        out.push((
            Kind::Shares,
            format!("{side} {} {underlying}", shares.abs()),
            vec![(stock, shares)],
        ));
    }

    // 2. Rolls of each short option, one listed strike each way.
    for leg in position.legs() {
        let Instrument::Option(contract) = &leg.instrument else {
            continue;
        };
        if leg.quantity.is_long() {
            continue;
        }
        let strikes: Vec<Strike> = inputs
            .chain
            .slice(contract.expiry)
            .map(|s| s.side(contract.right).strikes().collect())
            .unwrap_or_default();
        let Some(at) = strikes.iter().position(|&s| s == contract.strike) else {
            continue;
        };
        let n = i64::from(leg.quantity.get());
        let neighbours = [
            (Kind::RollDown, at.checked_sub(1)),
            (Kind::RollUp, Some(at + 1).filter(|&i| i < strikes.len())),
        ];
        for (kind, index) in neighbours {
            let Some(index) = index else { continue };
            let to = vega_domain::Contract {
                strike: strikes[index],
                ..contract.clone()
            };
            out.push((
                kind,
                format!(
                    "Roll {} {} to {}",
                    contract.expiry,
                    describe(contract),
                    describe(&to)
                ),
                vec![(leg.instrument.clone(), -n), (Instrument::Option(to), n)],
            ));
        }
    }

    // 3. One more and one fewer of each long option.
    let longs: Vec<&Leg> = position
        .legs()
        .iter()
        .filter(|l| l.quantity.is_long() && matches!(l.instrument, Instrument::Option(_)))
        .collect();
    for leg in &longs {
        out.push((
            Kind::AddLong,
            format!("Buy 1 more {}", name(&leg.instrument)),
            vec![(leg.instrument.clone(), 1)],
        ));
    }
    for leg in &longs {
        out.push((
            Kind::RemoveLong,
            format!("Sell 1 {}", name(&leg.instrument)),
            vec![(leg.instrument.clone(), -1)],
        ));
    }

    // 4 and 5. Close half, close all.
    let half: Vec<(Instrument, i64)> = position
        .legs()
        .iter()
        .map(|l| {
            let n = i64::from(l.quantity.get());
            (l.instrument.clone(), -(n.signum() * (n.abs() / 2)))
        })
        .filter(|(_, n)| *n != 0)
        .collect();
    if !half.is_empty() {
        out.push((Kind::CloseHalf, "Close half".to_string(), half));
    }
    let all: Vec<(Instrument, i64)> = position
        .legs()
        .iter()
        .map(|l| (l.instrument.clone(), -i64::from(l.quantity.get())))
        .collect();
    out.push((Kind::CloseAll, "Close all".to_string(), all));

    out.into_iter()
        .filter(|(_, _, trades)| passes_checks(inputs, trades))
        .map(|(kind, label, trades)| {
            let (cash, friction) = cost(inputs, &trades)?;
            Ok(Candidate {
                kind,
                label,
                result: apply(position, &trades),
                trades,
                cash,
                friction,
            })
        })
        .collect()
}

fn describe(contract: &vega_domain::Contract) -> String {
    let right = match contract.right {
        vega_domain::Right::Call => "C",
        vega_domain::Right::Put => "P",
    };
    format!("{}{right}", contract.strike)
}

fn name(instrument: &Instrument) -> String {
    match instrument {
        Instrument::Option(c) => format!("{} {}", c.expiry, describe(c)),
        Instrument::Shares(symbol) => symbol.to_string(),
    }
}

/// M4-01's checks on the trade as an order on the position held.
fn passes_checks(inputs: &Inputs<'_>, trades: &[(Instrument, i64)]) -> bool {
    let position = inputs.position;
    let legs = trades.iter().map(|(instrument, n)| {
        let held: i64 = position
            .legs()
            .iter()
            .filter(|l| l.instrument == *instrument)
            .map(|l| i64::from(l.quantity.get()))
            .sum();
        // Reducing what is held closes; anything else opens.
        let intent = if held != 0 && held.signum() != n.signum() && n.abs() <= held.abs() {
            Intent::Close
        } else {
            Intent::Open
        };
        let side = if *n > 0 { Side::Buy } else { Side::Sell };
        (instrument.clone(), side, intent, n.unsigned_abs())
    });
    OrderDraft::of_counts(position.underlying().clone(), legs)
        .with_holding(position)
        // The checks read no price; they only need one set.
        .with_limit(Decimal::ZERO)
        .validate(&inputs.permissions)
        .is_ok()
}

/// What the trade pays at the fill, and what that costs over mid.
fn cost(
    inputs: &Inputs<'_>,
    trades: &[(Instrument, i64)],
) -> Result<(Decimal, Decimal), AdjustmentError> {
    let (mut cash, mut at_mid) = (Decimal::ZERO, Decimal::ZERO);
    for (instrument, n) in trades {
        let (mid, half) = match instrument {
            Instrument::Shares(_) => (inputs.chain.spot().value(), inputs.share_half_spread),
            Instrument::Option(c) => {
                let row = inputs
                    .chain
                    .get(c.expiry, c.strike, c.right)
                    .ok_or_else(|| AdjustmentError::NotQuoted(name(instrument)))?;
                let (bid, ask) = (row.quote.bid().value(), row.quote.ask().value());
                ((bid + ask) / Decimal::TWO, (ask - bid) / Decimal::TWO)
            }
        };
        let size = Decimal::from(*n) * Decimal::from(instrument.multiplier().get());
        let slip = inputs.fill * half;
        let price = if *n > 0 { mid + slip } else { mid - slip };
        cash += size * price;
        at_mid += size * mid;
    }
    Ok((cash, cash - at_mid))
}

/// The position after the trades, legs netted; `None` if nothing is left.
pub fn apply(position: &Strategy, trades: &[(Instrument, i64)]) -> Option<Strategy> {
    let mut net: Vec<(Instrument, i64)> = position
        .legs()
        .iter()
        .map(|l| (l.instrument.clone(), i64::from(l.quantity.get())))
        .collect();
    for (instrument, n) in trades {
        match net.iter_mut().find(|(i, _)| i == instrument) {
            Some((_, held)) => *held += n,
            None => net.push((instrument.clone(), *n)),
        }
    }
    let legs: Vec<Leg> = net
        .into_iter()
        .filter(|(_, n)| *n != 0)
        .map(|(instrument, n)| {
            let n = i32::try_from(n).expect("a position's size fits an i32");
            Leg::new(instrument, Quantity::new(n).expect("non-zero"))
        })
        .collect();
    (!legs.is_empty()).then(|| Strategy::new(legs).expect("netted legs form a strategy"))
}

/// How risk is measured.
#[derive(Clone, Copy)]
pub struct RiskModel<'a> {
    /// Today's market; the position is valued now and at the horizon on it.
    pub market: SurfaceMarket<'a>,
    pub horizon: NaiveDate,
    /// Lognormal terminal prices: vol per year, drifting at the rate less
    /// the carry yield (a dividend or a borrow cost), to the horizon
    /// `years` away. Their mean is spot · e^((rate − carry)·years), the
    /// forward.
    pub vol: f64,
    pub rate: f64,
    pub carry_yield: f64,
    pub years: f64,
    pub seed: u64,
    pub paths: usize,
    /// CVaR level: 0.95 is the worst 5%.
    pub level: f64,
}

/// A position's risk to the horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Risk {
    /// CVaR as profit and loss: negative for a loss.
    pub cvar: f64,
    pub variance: f64,
}

/// A candidate with its risk, and the score it is ranked by.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    pub candidate: Candidate,
    pub risk: Risk,
    /// CVaR after less CVaR before: positive when tail risk falls.
    pub cvar_reduction: f64,
    /// `cvar_reduction` per dollar of friction.
    pub per_dollar: f64,
}

impl RiskModel<'_> {
    /// The terminal prices every candidate is scored on.
    pub fn terminals(&self) -> Vec<f64> {
        self.terminals_from(self.market.vols.spot())
    }

    /// [`Self::terminals`] with the underlying starting at `spot` and not
    /// at the market's own: the same draws, from another price.
    pub fn terminals_from(&self, spot: f64) -> Vec<f64> {
        let drift = (self.rate - self.carry_yield - 0.5 * self.vol * self.vol) * self.years;
        let scale = self.vol * self.years.sqrt();
        (0..self.paths)
            .map(|i| {
                let z = Normals::new(self.seed, i as u64).next_normal();
                spot * (drift + scale * z).exp()
            })
            .collect()
    }

    /// `position`'s value now, and at the horizon at each of `terminals`,
    /// in closed form (Black-Scholes) on this model's market.
    pub fn values(&self, position: &Strategy, terminals: &[f64]) -> Valued {
        let profile = MultiExpiryProfile::new(position, Money::ZERO, self.market, BlackScholes)
            .expect("today's market is valid");
        let spot = self.market.vols.spot();
        let now = profile
            .at(self.market.vols.today())
            .expect("today is a valid horizon")
            .value_at(spot);
        let at = profile
            .at(self.horizon)
            .expect("the horizon is on or before the position's first expiry");
        Valued {
            now,
            at_horizon: terminals.iter().map(|&s| at.value_at(s)).collect(),
        }
    }

    /// The risk of holding `position` to the horizon; nothing held is no
    /// risk.
    pub fn risk(&self, position: Option<&Strategy>, terminals: &[f64]) -> Risk {
        self.risk_of(position.map(|p| self.values(p, terminals)))
    }

    /// The risk of a position valued as `valued`; `None` is nothing held.
    pub fn risk_of(&self, valued: Option<Valued>) -> Risk {
        let Some(valued) = valued else {
            return Risk {
                cvar: 0.0,
                variance: 0.0,
            };
        };
        let now = valued.now;
        let pnl: Vec<f64> = valued.at_horizon.iter().map(|&v| v - now).collect();
        let n = pnl.len() as f64;
        let mean = pnl.iter().sum::<f64>() / n;
        let variance = pnl.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n;
        let cvar = Outcomes::new(pnl)
            .and_then(|o| o.cvar(self.level))
            .map(|e| e.value)
            .expect("finite outcomes and a valid level");
        Risk { cvar, variance }
    }
}

/// A position's value now, and at the horizon at each terminal price.
#[derive(Debug, Clone, PartialEq)]
pub struct Valued {
    pub now: f64,
    pub at_horizon: Vec<f64>,
}

/// Points a value is priced at when it is read [`between`] them.
pub const VALUE_POINTS: usize = 129;

/// `value` at each of `at`, read linearly between [`VALUE_POINTS`] points
/// spanning them: a tree is priced a hundred-odd times, not once a path.
pub fn between(value: impl Fn(f64) -> f64, at: &[f64]) -> Vec<f64> {
    let (low, high) = at
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), &s| (l.min(s), h.max(s)));
    if at.is_empty() || high <= low {
        return at.iter().map(|&s| value(s)).collect();
    }
    let step = (high - low) / (VALUE_POINTS - 1) as f64;
    let points: Vec<f64> = (0..VALUE_POINTS)
        .map(|i| value(low + step * i as f64))
        .collect();
    at.iter()
        .map(|&s| {
            let x = (s - low) / step;
            let i = (x.floor() as usize).min(VALUE_POINTS - 2);
            let w = x - i as f64;
            points[i] + w * (points[i + 1] - points[i])
        })
        .collect()
}

/// The position's own risk, and the candidates scored and ranked by risk
/// removed per dollar, largest first; ties keep the generator's order.
/// Positions are valued in closed form on the model's market.
pub fn rank(
    position: &Strategy,
    candidates: Vec<Candidate>,
    model: &RiskModel<'_>,
) -> (Risk, Vec<Scored>) {
    rank_by(position, candidates, model, &|p, terminals| {
        model.values(p, terminals)
    })
}

/// [`rank`], with each position valued by `value`: given a position and
/// the terminal prices, its value now and at the horizon at each. This is
/// how a caller that prices another way, such as American options on a
/// tree, scores candidates as it values everything else.
pub fn rank_by(
    position: &Strategy,
    candidates: Vec<Candidate>,
    model: &RiskModel<'_>,
    value: &dyn Fn(&Strategy, &[f64]) -> Valued,
) -> (Risk, Vec<Scored>) {
    rank_at(position, candidates, model, model.market.vols.spot(), value)
}

/// [`rank_by`], with the terminal prices drawn from `spot` and not from
/// the market's own: how candidates are ranked at a price the underlying
/// has not reached (M10-09). `value` must value each position at that
/// price too.
pub fn rank_at(
    position: &Strategy,
    candidates: Vec<Candidate>,
    model: &RiskModel<'_>,
    spot: f64,
    value: &dyn Fn(&Strategy, &[f64]) -> Valued,
) -> (Risk, Vec<Scored>) {
    let terminals = model.terminals_from(spot);
    let before = model.risk_of(Some(value(position, &terminals)));
    let mut scored: Vec<Scored> = candidates
        .into_iter()
        .map(|candidate| {
            let risk = model.risk_of(candidate.result.as_ref().map(|p| value(p, &terminals)));
            let cvar_reduction = risk.cvar - before.cvar;
            let friction: f64 = candidate.friction.try_into().unwrap_or(f64::NAN);
            let per_dollar = if friction > 0.0 {
                cvar_reduction / friction
            } else {
                f64::INFINITY.copysign(cvar_reduction)
            };
            Scored {
                candidate,
                risk,
                cvar_reduction,
                per_dollar,
            }
        })
        .collect();
    scored.sort_by(|a, b| b.per_dollar.total_cmp(&a.per_dollar));
    (before, scored)
}
