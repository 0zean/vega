//! The hedge plan: what to do, and at what price, if the market moves
//! against a position entered now (docs/PLAN.md unit M10-09).
//!
//! From today's spot the plan walks down and up. On each side it finds the
//! price at which adjusted delta (M5-02) reaches an edge of the no-trade
//! band (M5-03), names the trade that brings it back to zero there, applies
//! that trade, and goes on from the hedged position, for at most
//! [`STEPS`] steps a side.
//!
//! **The band** is held where the caller measured it: one half-width, in
//! shares, for every step. Each step's price is searched for as the strip's
//! triggers are ([`crate::band::triggers`]), from the step before it to the
//! end of the strip's own grid, so the first step each way is the strip's
//! trigger. A position whose delta is already outside the band at spot is
//! walked the same way: its first step is where delta next meets an edge.
//!
//! **The trade** is shares, the whole number nearest minus the adjusted
//! delta, where that is a purchase, or a sale the shares held cover, or the
//! stock can be borrowed. Otherwise it is an option candidate of M5-04,
//! generated for the position as hedged so far and ranked at that price:
//! the best ranked of those that leave adjusted delta inside the band. A
//! candidate is costed on today's quotes, since there are no others.
//!
//! **Cost.** A share step costs shares × price × k, with k the proportional
//! cost the band was built on. An option step costs its candidate's
//! friction: what the fill costs over mid.
//!
//! **Profit and loss** on arriving at a step is the position's own, on the
//! evaluation date at that price, less the cost of the steps before it.
//! What the hedges themselves have gained or lost by then is not in it.

use vega_domain::{ChainSnapshot, Decimal, Instrument, Money, NaiveDate, Permissions, Strategy};

use crate::adjusted_delta::{SpotVol, adjusted_delta};
use crate::adjustments::{self, Inputs, Kind, RiskModel, Valued, between};
use crate::band::{TriggerGrid, triggers};
use crate::multi_expiry::{Horizon, MultiExpiryProfile};
use crate::pricer::Pricer;
use crate::profile::ProfileError;

/// The most steps on a side.
pub const STEPS: usize = 3;
/// A band narrower than this many shares is no band: the position has no
/// gamma to hedge.
pub const NO_BAND: f64 = 1e-6;

/// What the plan is drawn up from.
#[derive(Clone)]
pub struct PlanInputs<'a> {
    pub position: &'a Strategy,
    /// What the position cost to enter: the plan's profit and loss is
    /// measured from it.
    pub entry_cost: Money,
    /// Today's chain: the strikes a roll can go to, and the quotes an
    /// option trade is costed on.
    pub chain: &'a ChainSnapshot,
    /// The date the plan is drawn up for; today's is the moment the vols
    /// were observed.
    pub evaluate_on: NaiveDate,
    /// The implied-vol response the adjusted delta uses.
    pub response: SpotVol,
    /// The no-trade band's half-width, in shares.
    pub half_width: f64,
    /// Proportional cost of trading shares: 0.002 is 20 basis points.
    pub cost: f64,
    /// Whether the underlying can be borrowed to sell short.
    pub borrowable: bool,
    pub permissions: Permissions,
    /// How an option trade fills, as [`Inputs::fill`] and
    /// [`Inputs::share_half_spread`].
    pub fill: Decimal,
    pub share_half_spread: Decimal,
    /// How option candidates are ranked, and the market everything is
    /// valued on. Its `years` run from the evaluation date to its horizon.
    pub risk: RiskModel<'a>,
}

/// What a step trades.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedTrade {
    pub kind: Kind,
    /// In words: "Buy 6 UVXY", "Roll 2026-12-18 25C to 26C".
    pub label: String,
    /// Each instrument traded, with its signed quantity.
    pub trades: Vec<(Instrument, i64)>,
}

/// One step of the plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The underlying's price at which adjusted delta reaches the band's
    /// edge.
    pub price: f64,
    /// The move from today's spot, as a fraction: −0.099 is 9.9% down.
    pub change: f64,
    /// Adjusted delta there, in shares, before the trade.
    pub delta: f64,
    pub trade: PlannedTrade,
    /// What the trade costs, in dollars.
    pub cost: f64,
    /// Adjusted delta there once the trade is done.
    pub delta_after: f64,
    /// The position's profit or loss on arriving, less the cost of the
    /// steps before this one.
    pub pnl: f64,
}

/// Why a side has no further step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It has [`STEPS`] steps.
    Complete,
    /// Adjusted delta does not reach an edge of the band again across the
    /// grid.
    NoCrossing,
    /// The position has no gamma, so there is no band and nothing to hedge.
    NoGamma,
    /// At the next edge there is no trade to name: the delta rounds to no
    /// shares, or the shares cannot be sold short and no option candidate
    /// brings delta inside the band.
    NoTrade,
    /// The last step closed the position.
    Closed,
}

/// The steps on one side of spot, nearest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Side {
    pub steps: Vec<Step>,
    pub ended: Ended,
}

/// The plan: what to do if the price falls, and if it rises.
#[derive(Debug, Clone, PartialEq)]
pub struct HedgePlan {
    pub below: Side,
    pub above: Side,
}

/// Why no plan was drawn up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// `keep_going` said to stop.
    #[error("the plan was stopped")]
    Stopped,
    #[error(transparent)]
    Profile(#[from] ProfileError),
}

/// `profile` on `on`: at the moment its vols were observed when that is
/// their own date, as an analysis evaluates today, and otherwise at that
/// date's close.
pub fn evaluated<'p, P: Pricer>(
    profile: &'p MultiExpiryProfile<'p, P>,
    on: NaiveDate,
) -> Result<Horizon<'p, P>, ProfileError> {
    if on == profile.as_of() {
        Ok(profile.now())
    } else {
        profile.at(on)
    }
}

/// The plan for `inputs`, every option priced by `pricer`. `keep_going` is
/// asked before each step is searched for; once it says no the plan is
/// abandoned with [`PlanError::Stopped`].
pub fn plan<P: Pricer + Copy>(
    inputs: &PlanInputs<'_>,
    pricer: P,
    keep_going: &dyn Fn() -> bool,
) -> Result<HedgePlan, PlanError> {
    let spot = inputs.risk.market.vols.spot();
    // A half-width that is not a number is no band either.
    if inputs.half_width.is_nan() || inputs.half_width <= NO_BAND {
        let none = Side {
            steps: Vec::new(),
            ended: Ended::NoGamma,
        };
        return Ok(HedgePlan {
            below: none.clone(),
            above: none,
        });
    }
    let grid = TriggerGrid::around(spot);
    Ok(HedgePlan {
        below: side(inputs, pricer, grid.low, keep_going)?,
        above: side(inputs, pricer, grid.high, keep_going)?,
    })
}

/// The steps from spot toward `end`.
fn side<P: Pricer + Copy>(
    inputs: &PlanInputs<'_>,
    pricer: P,
    end: f64,
    keep_going: &dyn Fn() -> bool,
) -> Result<Side, PlanError> {
    let market = inputs.risk.market;
    let spot = market.vols.spot();
    let h = inputs.half_width;
    let stock = Instrument::Shares(inputs.position.underlying().clone());
    let own = MultiExpiryProfile::new(inputs.position, inputs.entry_cost, market, pricer)?;
    let own = evaluated(&own, inputs.evaluate_on)?;
    // Adjusted delta of a position on the evaluation date at a price.
    let delta_of = |position: &Strategy, price: f64| -> Result<f64, ProfileError> {
        let profile = MultiExpiryProfile::new(position, Money::ZERO, market, pricer)?;
        let at = evaluated(&profile, inputs.evaluate_on)?;
        Ok(adjusted_delta(&at.greeks_at(price), &inputs.response).adjusted)
    };

    let mut held = Some(inputs.position.clone());
    let mut from = spot;
    let mut spent = 0.0;
    let mut steps: Vec<Step> = Vec::new();
    let ended = loop {
        if steps.len() == STEPS {
            break Ended::Complete;
        }
        let Some(position) = &held else {
            break Ended::Closed;
        };
        if !keep_going() {
            return Err(PlanError::Stopped);
        }
        let profile = MultiExpiryProfile::new(position, Money::ZERO, market, pricer)?;
        let at = evaluated(&profile, inputs.evaluate_on)?;
        let delta = |s: f64| adjusted_delta(&at.greeks_at(s), &inputs.response).adjusted;
        let search = TriggerGrid {
            low: from.min(end),
            high: from.max(end),
            steps: TriggerGrid::around(spot).steps,
        };
        let found = triggers(delta, from, h, &search);
        let crossing = if end < from { found.below } else { found.above };
        // Strictly further from spot than the step before.
        let Some(price) = crossing.filter(|p| (p - from) * (end - from) > 0.0) else {
            break Ended::NoCrossing;
        };
        let before = delta(price);
        let shares = -(before.round() as i64);
        if shares == 0 {
            break Ended::NoTrade;
        }
        let shares_held: i64 = position
            .legs()
            .iter()
            .filter(|l| l.instrument == stock)
            .map(|l| i64::from(l.quantity.get()))
            .sum();
        let (trade, cost, result) = if inputs.borrowable || shares_held + shares >= 0 {
            let side = if shares > 0 { "Buy" } else { "Sell" };
            let trades = vec![(stock.clone(), shares)];
            let result = adjustments::apply(position, &trades);
            let trade = PlannedTrade {
                kind: Kind::Shares,
                label: format!("{side} {} {}", shares.abs(), position.underlying()),
                trades,
            };
            (trade, shares.abs() as f64 * price * inputs.cost, result)
        } else {
            match option_step(inputs, pricer, position, price, before)? {
                Some(step) => step,
                None => break Ended::NoTrade,
            }
        };
        let delta_after = match &result {
            Some(result) => delta_of(result, price)?,
            None => 0.0,
        };
        steps.push(Step {
            price,
            change: price / spot - 1.0,
            delta: before,
            trade,
            cost,
            delta_after,
            pnl: own.pnl_at(price) - spent,
        });
        spent += cost;
        from = price;
        held = result;
    };
    Ok(Side { steps, ended })
}

/// A step's trade, what it costs and the position it leaves.
type Chosen = (PlannedTrade, f64, Option<Strategy>);

/// The option candidates for `position` with the underlying at `price`,
/// ranked there as M5-04 ranks them, best first: each valued on the
/// evaluation date at `price` and at the ranking's horizon at terminal
/// prices drawn from `price`.
pub fn ranked_at<P: Pricer + Copy>(
    inputs: &PlanInputs<'_>,
    pricer: P,
    position: &Strategy,
    price: f64,
    delta: f64,
) -> Result<Vec<adjustments::Scored>, ProfileError> {
    let Ok(candidates) = adjustments::candidates(&Inputs {
        position,
        chain: inputs.chain,
        delta_shares: delta,
        borrowable: inputs.borrowable,
        permissions: inputs.permissions,
        fill: inputs.fill,
        share_half_spread: inputs.share_half_spread,
    }) else {
        // A leg with no quote cannot be costed: nothing is offered.
        return Ok(Vec::new());
    };
    let candidates: Vec<_> = candidates
        .into_iter()
        .filter(|c| c.kind != Kind::Shares)
        .collect();
    let market = inputs.risk.market;
    // Every position valued must be valid on this market, or none is ranked.
    let value = |held: &Strategy, terminals: &[f64]| -> Result<Valued, ProfileError> {
        let profile = MultiExpiryProfile::new(held, Money::ZERO, market, pricer)?;
        let now = evaluated(&profile, inputs.evaluate_on)?.value_at(price);
        let horizon = profile.at(inputs.risk.horizon.max(inputs.evaluate_on))?;
        Ok(Valued {
            now,
            at_horizon: between(|s| horizon.value_at(s), terminals),
        })
    };
    let failed = std::cell::Cell::new(None);
    let (_, ranked) = adjustments::rank_at(
        position,
        candidates,
        &inputs.risk,
        price,
        &|held, terminals| {
            value(held, terminals).unwrap_or_else(|error| {
                failed.set(Some(error));
                Valued {
                    now: 0.0,
                    at_horizon: vec![0.0; terminals.len()],
                }
            })
        },
    );
    match failed.get() {
        Some(error) => Err(error),
        None => Ok(ranked),
    }
}

/// The best-ranked option candidate at `price` that leaves adjusted delta
/// inside the band, if there is one.
fn option_step<P: Pricer + Copy>(
    inputs: &PlanInputs<'_>,
    pricer: P,
    position: &Strategy,
    price: f64,
    delta: f64,
) -> Result<Option<Chosen>, ProfileError> {
    for scored in ranked_at(inputs, pricer, position, price, delta)? {
        let candidate = scored.candidate;
        let after = match &candidate.result {
            None => 0.0,
            Some(result) => {
                let profile =
                    MultiExpiryProfile::new(result, Money::ZERO, inputs.risk.market, pricer)?;
                let at = evaluated(&profile, inputs.evaluate_on)?;
                adjusted_delta(&at.greeks_at(price), &inputs.response).adjusted
            }
        };
        if after.abs() <= inputs.half_width {
            let friction: f64 = candidate.friction.try_into().unwrap_or(f64::NAN);
            return Ok(Some((
                PlannedTrade {
                    kind: candidate.kind,
                    label: candidate.label,
                    trades: candidate.trades,
                },
                friction,
                candidate.result,
            )));
        }
    }
    Ok(None)
}
