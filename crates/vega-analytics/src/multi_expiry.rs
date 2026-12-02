//! Profit and loss for a position whose options expire on different dates,
//! up to the first expiry (docs/DESIGN.md sections 6.3 and 6.4).
//!
//! At a horizon an option that expires on it is worth its intrinsic value.
//! Every other option is still alive, so its value needs an implied vol
//! nobody knows yet: a [`VolDynamics`] supplies it from today's vols, and
//! the IV band shifts those surviving vols in parallel by a chosen width
//! either way. Because max profit and max loss then depend on the model,
//! over a band they are reported as a range, [`Extreme::ModelDependent`].
//!
//! Past the first expiry the position is a different position:
//! [`roll_forward`] settles what has expired and gives the rest.

use vega_domain::{
    Decimal, Deliverable, ExerciseStyle, Expiry, Instrument, Leg, Money, NaiveDate, Price,
    Quantity, Right, Strategy, StrategyError,
};
pub use vega_quant::rates::{RateCurve, RateCurveError};
use vega_quant::roots::minimize;

use crate::dynamics::{ImpliedVols, MIN_VOL, VolDynamics, VolQuery};
use crate::forward::CarryCurve;
use crate::grid::SpotGrid;
use crate::payoff::Extreme;
use crate::pricer::{MarketPoint, OptionTerms, Pricer};
use crate::profile::{Curve, PositionGreeks, ProfileError, zeros};

/// Extremes are searched this far either side of today's spot, as a factor.
const SEARCH_SPAN: f64 = 20.0;
/// Points in the extreme search, evenly spaced in log price.
const SEARCH_POINTS: usize = 1001;
/// Spot → 0 and spot → ∞ are read at today's spot times these.
const NEAR_ZERO: f64 = 1e-6;
const NEAR_INFINITY: f64 = 1e6;

/// Everything except spot a multi-expiry valuation needs. Today's date and
/// spot are those of `vols`.
#[derive(Clone, Copy)]
pub struct SurfaceMarket<'a> {
    pub rates: &'a RateCurve,
    /// Dividends less borrow cost, as a yield, by tenor from today: each leg
    /// carries its own expiry's.
    pub carry: &'a CarryCurve,
    pub vols: &'a dyn ImpliedVols,
    pub dynamics: &'a dyn VolDynamics,
}

#[derive(Debug, Clone, Copy)]
enum Holding {
    Option {
        right: Right,
        style: ExerciseStyle,
        strike: f64,
        expiry: Expiry,
        /// Signed quantity times multiplier.
        size: f64,
    },
    Shares {
        size: f64,
    },
}

/// A strategy's profit and loss as a function of spot, date and the vol
/// assumption for surviving legs.
pub struct MultiExpiryProfile<'a, P> {
    holdings: Vec<Holding>,
    cost: f64,
    upside_slope: f64,
    first_expiry: Option<Expiry>,
    market: SurfaceMarket<'a>,
    pricer: P,
}

impl<'a, P: Pricer> MultiExpiryProfile<'a, P> {
    /// `cost` is the net amount paid to enter: positive for a debit,
    /// negative for a credit.
    pub fn new(
        strategy: &Strategy,
        cost: Money,
        market: SurfaceMarket<'a>,
        pricer: P,
    ) -> Result<Self, ProfileError> {
        let spot = market.vols.spot();
        if !(spot.is_finite() && spot > 0.0) {
            return Err(ProfileError::InvalidMarket);
        }
        let cost = cost.as_f64();
        if !cost.is_finite() {
            return Err(ProfileError::InvalidCost);
        }
        let holdings = strategy
            .legs()
            .iter()
            .map(|leg| {
                let size =
                    f64::from(leg.quantity.get()) * f64::from(leg.instrument.multiplier().get());
                match &leg.instrument {
                    Instrument::Option(c) => Holding::Option {
                        right: c.right,
                        style: c.style,
                        strike: c.strike.as_f64(),
                        expiry: c.expiry,
                        size,
                    },
                    Instrument::Shares(_) => Holding::Shares { size },
                }
            })
            .collect();
        Ok(Self {
            holdings,
            cost,
            upside_slope: strategy.upside_slope() as f64,
            first_expiry: strategy.expiries().first().copied(),
            market,
            pricer,
        })
    }

    /// The date today's vols were observed, and the position entered.
    pub fn as_of(&self) -> NaiveDate {
        self.market.vols.today()
    }

    /// The profile on `horizon`, from the as-of date up to and including
    /// the first expiry, with surviving vols as the dynamics give them.
    pub fn at(&self, horizon: NaiveDate) -> Result<Horizon<'_, P>, ProfileError> {
        if horizon < self.as_of() {
            return Err(ProfileError::HorizonBeforeAsOf);
        }
        if self.first_expiry.is_some_and(|e| horizon > e.date()) {
            return Err(ProfileError::HorizonPastFirstExpiry);
        }
        Ok(Horizon {
            profile: self,
            horizon,
            now: false,
            shift: 0.0,
            tenor_shock: 0.0,
        })
    }

    /// The profile at the moment today's vols were observed: every option
    /// has the time from that instant left, so one expiring today is still
    /// alive until its close. [`Self::at`] on today's date is its close.
    pub fn now(&self) -> Horizon<'_, P> {
        Horizon {
            profile: self,
            horizon: self.as_of(),
            now: true,
            shift: 0.0,
            tenor_shock: 0.0,
        }
    }
}

/// A profile fixed to one date and one vol shift: profit and loss as a
/// function of spot.
pub struct Horizon<'p, P> {
    profile: &'p MultiExpiryProfile<'p, P>,
    horizon: NaiveDate,
    /// The horizon is the moment of observation, not the close of its date.
    now: bool,
    shift: f64,
    /// A vol shock at the 30-day tenor, scaled to each surviving leg.
    tenor_shock: f64,
}

impl<P> Clone for Horizon<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for Horizon<'_, P> {}

impl<P: Pricer> Horizon<'_, P> {
    pub fn horizon(&self) -> NaiveDate {
        self.horizon
    }

    /// Days from the horizon to `expiry`'s close.
    fn days_left(&self, expiry: Expiry) -> f64 {
        let days = expiry.days_from(self.horizon) as f64;
        if self.now {
            days + self.profile.market.vols.offset_days()
        } else {
            days
        }
    }

    /// The parallel shift on surviving vols, in vol (0.15 is 15 points).
    pub fn shift(&self) -> f64 {
        self.shift
    }

    /// The same horizon with surviving vols shifted by a further `by`.
    pub fn shifted(&self, by: f64) -> Self {
        Self {
            shift: self.shift + by,
            ..*self
        }
    }

    /// The same horizon with surviving vols moved by `shock` at the 30-day
    /// tenor, each leg's by `shock · √(30 / days to its expiry)`: front
    /// vols move more than back ones, as they do when vol spikes.
    pub fn tenor_shocked(&self, shock: f64) -> Self {
        Self {
            tenor_shock: self.tenor_shock + shock,
            ..*self
        }
    }

    /// What the position is worth if the underlying is at `spot` on the
    /// horizon date: its profit and loss plus what it cost.
    pub fn value_at(&self, spot: f64) -> f64 {
        self.pnl_at(spot) + self.profile.cost
    }

    /// The band's two edges: surviving vols `width` lower and higher.
    pub fn band(&self, width: f64) -> (Self, Self) {
        (self.shifted(-width), self.shifted(width))
    }

    /// Whether any option is still alive on the horizon date, so the vol
    /// assumption matters.
    pub fn has_surviving_legs(&self) -> bool {
        self.profile.holdings.iter().any(|h| match h {
            Holding::Option { expiry, .. } => self.days_left(*expiry) > 0.0,
            Holding::Shares { .. } => false,
        })
    }

    /// Profit (positive) or loss (negative) if the underlying is at `spot`
    /// on the horizon date.
    pub fn pnl_at(&self, spot: f64) -> f64 {
        let value: f64 = self
            .profile
            .holdings
            .iter()
            .map(|holding| match self.state(holding, spot) {
                State::Shares { size } => size * spot,
                State::Expired {
                    right,
                    strike,
                    size,
                    ..
                } => size * intrinsic(right, spot, strike),
                State::Live {
                    terms, point, size, ..
                } => size * self.profile.pricer.value(&terms, &point),
            })
            .sum();
        value - self.profile.cost
    }

    /// Position sensitivities if the underlying is at `spot` on the horizon
    /// date, by expiry and net, in the units shown on screen.
    ///
    /// Each surviving leg's Greeks are taken at the vol the dynamics give it
    /// there, held fixed: delta is the Black-Scholes delta, not one adjusted
    /// for vol moving with spot. An option expiring on the horizon
    /// contributes the slope of its intrinsic value to delta and nothing
    /// else; shares contribute delta only.
    pub fn greeks_at(&self, spot: f64) -> GreeksByExpiry {
        let mut buckets: Vec<ExpiryGreeks> = Vec::new();
        let mut shares = PositionGreeks::default();
        for holding in &self.profile.holdings {
            let (expiry, greeks) = match self.state(holding, spot) {
                State::Shares { size } => {
                    shares.delta_shares += size;
                    continue;
                }
                State::Expired {
                    right,
                    strike,
                    size,
                    expiry,
                } => {
                    let slope = match right {
                        Right::Call if spot > strike => 1.0,
                        Right::Put if spot < strike => -1.0,
                        _ => 0.0,
                    };
                    let greeks = PositionGreeks {
                        delta_shares: size * slope,
                        ..PositionGreeks::default()
                    };
                    (expiry, greeks)
                }
                State::Live {
                    terms,
                    point,
                    size,
                    expiry,
                } => {
                    let g = self.profile.pricer.greeks(&terms, &point);
                    let greeks = PositionGreeks {
                        delta_shares: size * g.delta,
                        gamma_shares_per_dollar: size * g.gamma,
                        vega_per_point: size * g.vega / 100.0,
                        theta_per_day: size * g.theta / Expiry::DAYS_PER_YEAR,
                    };
                    (expiry, greeks)
                }
            };
            match buckets.iter_mut().find(|b| b.expiry == expiry) {
                Some(bucket) => bucket.greeks = add(bucket.greeks, greeks),
                None => buckets.push(ExpiryGreeks {
                    expiry,
                    days: expiry.days_from(self.horizon).max(0),
                    greeks,
                }),
            }
        }
        buckets.sort_by_key(|b| b.expiry);
        let net = buckets.iter().fold(shares, |sum, b| add(sum, b.greeks));
        let tenor_weighted_vega = buckets
            .iter()
            .filter(|b| b.days > 0)
            .map(|b| b.greeks.vega_per_point * (TENOR_WEIGHT_DAYS / b.days as f64).sqrt())
            .sum();
        GreeksByExpiry {
            by_expiry: buckets,
            shares,
            net,
            tenor_weighted_vega,
        }
    }

    /// What a holding is on the horizon date with the underlying at `spot`.
    fn state(&self, holding: &Holding, spot: f64) -> State {
        let market = &self.profile.market;
        match *holding {
            Holding::Shares { size } => State::Shares { size },
            Holding::Option {
                right,
                style,
                strike,
                expiry,
                size,
            } => {
                let days = self.days_left(expiry);
                if days <= 0.0 {
                    return State::Expired {
                        right,
                        strike,
                        size,
                        expiry,
                    };
                }
                let query = VolQuery {
                    strike,
                    expiry,
                    spot,
                    at: self.horizon,
                };
                let vol = market.dynamics.vol(&query, market.vols).vol
                    + self.shift
                    + self.tenor_shock * (TENOR_WEIGHT_DAYS / days.max(1.0)).sqrt();
                State::Live {
                    terms: OptionTerms {
                        right,
                        style,
                        strike,
                        years: days / Expiry::DAYS_PER_YEAR,
                    },
                    point: MarketPoint {
                        spot,
                        rate: market.rates.rate(days),
                        carry_yield: market
                            .carry
                            .at(crate::dynamics::days_from_now(expiry, market.vols)),
                        vol: vol.max(MIN_VOL),
                    },
                    size,
                    expiry,
                }
            }
        }
    }

    /// Profit and loss at every point of `grid`.
    pub fn curve(&self, grid: &SpotGrid) -> Curve {
        let spots = grid.points().to_vec();
        let pnl = spots.iter().map(|&s| self.pnl_at(s)).collect();
        Curve::new(spots, pnl)
    }

    /// Spot prices within `grid` at which profit and loss is zero, ascending.
    pub fn breakevens(&self, grid: &SpotGrid) -> Vec<f64> {
        zeros(&self.curve(grid), |s| self.pnl_at(s))
    }

    /// The most that can be made at this horizon and shift.
    pub fn max_profit(&self) -> Extreme {
        if self.profile.upside_slope > 0.0 {
            return Extreme::Unbounded;
        }
        self.extreme(1.0)
    }

    /// The most that can be lost at this horizon and shift, as a negative
    /// amount.
    pub fn max_loss(&self) -> Extreme {
        if self.profile.upside_slope < 0.0 {
            return Extreme::Unbounded;
        }
        self.extreme(-1.0)
    }

    /// Max profit across the band of `width` either side: a range when
    /// surviving legs make it depend on the vol.
    pub fn max_profit_over(&self, width: f64) -> Extreme {
        self.over_band(width, Self::max_profit)
    }

    /// Max loss across the band of `width` either side.
    pub fn max_loss_over(&self, width: f64) -> Extreme {
        self.over_band(width, Self::max_loss)
    }

    fn over_band(&self, width: f64, extreme: impl Fn(&Self) -> Extreme) -> Extreme {
        let base = extreme(self);
        if width == 0.0 || !self.has_surviving_legs() {
            return base;
        }
        let (low, high) = self.band(width);
        let mut amounts = Vec::with_capacity(3);
        for e in [extreme(&low), base, extreme(&high)] {
            match e.amount() {
                Some(amount) => amounts.push(amount),
                None => return Extreme::Unbounded,
            }
        }
        Extreme::ModelDependent {
            low: *amounts.iter().min().expect("three amounts"),
            high: *amounts.iter().max().expect("three amounts"),
        }
    }

    /// The largest value of `sign`·P&L over spot in (0, ∞), with `sign` 1
    /// for profit and −1 for loss, when the upside does not run away.
    ///
    /// Candidates: spot → 0; spot → ∞ when the upside flattens; and the
    /// best point of a log grid across today's spot ÷ and × 20 with the
    /// strikes inserted, refined by Brent's method between its neighbours.
    fn extreme(&self, sign: f64) -> Extreme {
        let spot = self.profile.market.vols.spot();
        let value = |s: f64| sign * self.pnl_at(s);
        let mut best = (0.0, value(spot * NEAR_ZERO));
        if self.profile.upside_slope == 0.0 {
            let far = spot * NEAR_INFINITY;
            let candidate = value(far);
            if candidate > best.1 {
                best = (far, candidate);
            }
        }
        let width = SEARCH_SPAN.ln();
        let half = (SEARCH_POINTS - 1) / 2;
        let mut spots: Vec<f64> = (0..SEARCH_POINTS)
            .map(|i| spot * (width * (i as f64 - half as f64) / half as f64).exp())
            .collect();
        let (low, high) = (spots[0], spots[spots.len() - 1]);
        spots.extend(self.profile.holdings.iter().filter_map(|h| match *h {
            Holding::Option { strike, .. } if (low..=high).contains(&strike) => Some(strike),
            _ => None,
        }));
        spots.sort_by(f64::total_cmp);
        spots.dedup();
        // Only the best grid point is refined: a tree pricer's small ripples
        // make many shallow local extremes, and refining each costs a
        // hundred valuations for nothing.
        let values: Vec<f64> = spots.iter().map(|&s| value(s)).collect();
        let i = (0..spots.len())
            .max_by(|&a, &b| values[a].total_cmp(&values[b]))
            .expect("the search grid has points");
        let (mut at, mut v) = (spots[i], values[i]);
        if i > 0 && i + 1 < spots.len() {
            let (x, fx) = minimize(&mut |s| -value(s), (spots[i - 1], spots[i + 1]), 1e-10, 100);
            if -fx > v {
                (at, v) = (x, -fx);
            }
        }
        if v > best.1 {
            best = (at, v);
        }
        let decimal = |x: f64| {
            Decimal::try_from(x)
                .expect("a finite profit, loss or spot fits a decimal")
                .round_dp(6)
        };
        Extreme::Bounded {
            amount: Money::new(decimal(sign * best.1)),
            at: decimal(best.0),
        }
    }
}

/// A holding on the horizon date: shares, expired, or still trading.
enum State {
    Shares {
        size: f64,
    },
    Expired {
        right: Right,
        strike: f64,
        size: f64,
        expiry: Expiry,
    },
    Live {
        terms: OptionTerms,
        point: MarketPoint,
        size: f64,
        expiry: Expiry,
    },
}

fn add(a: PositionGreeks, b: PositionGreeks) -> PositionGreeks {
    PositionGreeks {
        delta_shares: a.delta_shares + b.delta_shares,
        gamma_shares_per_dollar: a.gamma_shares_per_dollar + b.gamma_shares_per_dollar,
        vega_per_point: a.vega_per_point + b.vega_per_point,
        theta_per_day: a.theta_per_day + b.theta_per_day,
    }
}

/// Vega is tenor-weighted by the square root of this over the days to
/// expiry: a 30-day vol move counts one-for-one, shorter tenors more,
/// longer ones less.
pub const TENOR_WEIGHT_DAYS: f64 = 30.0;

/// One expiry's share of a position's sensitivities.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ExpiryGreeks {
    pub expiry: Expiry,
    /// Calendar days from the horizon to expiry; zero once expired.
    pub days: i64,
    pub greeks: PositionGreeks,
}

/// A position's sensitivities by expiry, the shares' delta, and the net,
/// which the buckets and the shares sum to.
#[derive(Debug, Clone, PartialEq)]
pub struct GreeksByExpiry {
    /// Earliest expiry first.
    pub by_expiry: Vec<ExpiryGreeks>,
    pub shares: PositionGreeks,
    pub net: PositionGreeks,
    /// The sum over live expiries of vega per point times the square root
    /// of 30 over its days: front and back vols do not move one-for-one.
    pub tenor_weighted_vega: f64,
}

fn intrinsic(right: Right, spot: f64, strike: f64) -> f64 {
    match right {
        Right::Call => (spot - strike).max(0.0),
        Right::Put => (strike - spot).max(0.0),
    }
}

/// What is left of a position once its expired options have settled.
#[derive(Debug, Clone, PartialEq)]
pub struct Rolled {
    /// The surviving legs and any shares from exercise or assignment;
    /// `None` when nothing is left.
    pub strategy: Option<Strategy>,
    /// Cash from settlement: positive received, negative paid.
    pub cash: Money,
}

/// Why a position cannot be rolled forward.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RollError {
    #[error(
        "an expiring contract has a non-standard deliverable, so what it settles into is unknown"
    )]
    NonStandardDeliverable,
    #[error(transparent)]
    Strategy(#[from] StrategyError),
}

/// Settles every option expiring on or before `date` with the underlying
/// at `spot`. One that is in the money by any amount is exercised or
/// assigned: it becomes shares at its strike, entered at the strike, and
/// the strike is paid or received. One at or out of the money expires
/// worthless. Later legs are kept as they are.
pub fn roll_forward(
    strategy: &Strategy,
    date: NaiveDate,
    spot: Price,
) -> Result<Rolled, RollError> {
    let spot = spot.value();
    let mut legs = Vec::with_capacity(strategy.legs().len());
    let mut cash = Decimal::ZERO;
    for leg in strategy.legs() {
        let contract = match &leg.instrument {
            Instrument::Option(c) if c.expiry.date() <= date => c,
            _ => {
                legs.push(leg.clone());
                continue;
            }
        };
        let strike = contract.strike.value();
        let direction = match contract.right {
            Right::Call if spot > strike => 1,
            Right::Put if spot < strike => -1,
            _ => continue,
        };
        if contract.deliverable != Deliverable::Standard {
            return Err(RollError::NonStandardDeliverable);
        }
        let shares =
            i64::from(leg.quantity.get()) * i64::from(contract.multiplier.get()) * direction;
        let shares = i32::try_from(shares).map_err(|_| StrategyError::QuantityOverflow)?;
        cash -= Decimal::from(shares) * strike;
        let quantity = Quantity::new(shares).expect("a held leg has a non-zero quantity");
        let entry = Price::new(strike).expect("a strike is a valid price");
        legs.push(Leg::shares(contract.underlying.clone(), quantity).with_entry(entry));
    }
    let strategy = match Strategy::new(legs) {
        Ok(s) => Some(s),
        Err(StrategyError::Empty) => None,
        Err(e) => return Err(e.into()),
    };
    Ok(Rolled {
        strategy,
        cash: Money::new(cash),
    })
}
