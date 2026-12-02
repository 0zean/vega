//! The market's own model of one chain: what a live analysis prices with
//! (docs/DESIGN.md section 6.1).
//!
//! Built once per loaded chain, in three steps:
//!
//! 1. **Forwards.** Each expiry's implied forward and carry (M2-04). Where
//!    too few put-call pairs give one, the carry is taken as zero and
//!    flagged assumed.
//! 2. **Vols.** Our own implied vols, solved with the American pricer on
//!    that carry, from fresh two-sided quotes on the out-of-the-money side:
//!    puts below the forward, calls at and above it. A bid with no time
//!    value to imply a vol from is taken as [`MIN_BID_VOL`], which makes its
//!    band wide and so its weight in the fit small. A quote whose mid or ask
//!    gives no vol is left out.
//! 3. **Surface.** The gated eSSVI surface over those vols (M2-07). An
//!    expiry with fewer than three usable quotes, or one no arbitrage-free
//!    smile fits beside the others, is left out and reported
//!    [`SurfaceQuality::Missing`]; the surface interpolates across it.
//!
//! The model answers [`ImpliedVols`]: the vol of a strike at any tenor reads
//! the surface at ln(K / F) on that tenor's forward, from the rate curve and
//! the carry interpolated between expiries.
//!
//! Arbitrage repair (M2-05) is not applied: its conditions are on European
//! prices, and turning American quotes into European ones is its own step.

use serde::Serialize;
use vega_domain::{
    ChainSnapshot, Expiry, NaiveDate, QuoteQuality, Right, Stat, TimeDelta, market_date,
};
use vega_quant::american;
use vega_quant::black::Market;
use vega_quant::essvi::EssviError;
pub use vega_quant::essvi::{SliceQuotes, VolQuote};
use vega_quant::implied_vol;
use vega_quant::rates::RateCurve;
use vega_quant::surface::SurfaceError;
pub use vega_quant::surface::{ExpiryQuotes, SliceQuality, VolSurface};

use crate::dynamics::ImpliedVols;
use crate::forward::{CarryCurve, ExpiryForward, STEPS, implied_forwards};

/// The vol a bid with no time value is read as.
pub const MIN_BID_VOL: f64 = 1e-3;

/// How an expiry's smile entered the surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceQuality {
    /// Its eSSVI fit passed the gate.
    Fitted,
    /// Its fit failed the gate, so the surface uses its quotes.
    Fallback,
    /// Not on the surface: too few usable quotes, or no arbitrage-free
    /// smile beside the expiries around it.
    Missing,
}

/// What the model holds for one expiry.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpiryMarket {
    pub expiry: Expiry,
    pub days: i64,
    pub forward: f64,
    pub carry_yield: Stat<f64>,
    /// The carry is zero because none could be implied.
    pub carry_assumed: bool,
    pub quality: SurfaceQuality,
    /// Quotes the smile was fitted to.
    pub quotes: usize,
}

/// Why a chain gave no model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MarketError {
    #[error("no expiry has three quotes to imply a smile from")]
    NoVols,
}

/// One chain's forwards, carry and vol surface.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketModel {
    today: NaiveDate,
    spot: f64,
    rates: RateCurve,
    carry: CarryCurve,
    surface: VolSurface,
    expiries: Vec<ExpiryMarket>,
    /// How long before the close of `today` the chain was read, in days.
    offset_days: f64,
}

impl MarketModel {
    /// The model of `chain`, with quotes older than `stale_after` left out.
    pub fn build(
        chain: &ChainSnapshot,
        rates: RateCurve,
        stale_after: TimeDelta,
    ) -> Result<Self, MarketError> {
        let forwards = implied_forwards(chain, &rates, stale_after);
        let quotes = forwards
            .iter()
            .map(|f| expiry_quotes(chain, f, stale_after, Solver::American))
            .collect();
        Ok(Self::from_parts(
            market_date(chain.as_of()),
            chain.spot().as_f64(),
            rates,
            forwards,
            quotes,
        )?
        .observed_at(chain.as_of()))
    }

    /// The model of a chain whose prices are European values on a stated
    /// rate and carry yield, as the offline fixtures are: forwards spot ·
    /// e^((r − q)t), vols solved in closed form. Reading such mids with the
    /// American solver would mistake their missing early-exercise value for
    /// lower put vols.
    pub fn european(
        chain: &ChainSnapshot,
        rate: f64,
        carry_yield: f64,
        stale_after: TimeDelta,
    ) -> Result<Self, MarketError> {
        let today = market_date(chain.as_of());
        let spot = chain.spot().as_f64();
        let forwards: Vec<ExpiryForward> = chain
            .expiries()
            .map(|expiry| {
                let days = expiry.days_from(today);
                let years = expiry.years_from(chain.as_of());
                ExpiryForward {
                    expiry,
                    days,
                    rate,
                    carry_yield: Stat::Value(carry_yield),
                    forward: spot * ((rate - carry_yield) * years).exp(),
                    assumed: false,
                    pairs: 0,
                }
            })
            .collect();
        let quotes = forwards
            .iter()
            .map(|f| expiry_quotes(chain, f, stale_after, Solver::European))
            .collect();
        let rates = RateCurve::flat(rate).map_err(|_| MarketError::NoVols)?;
        Ok(Self::from_parts(today, spot, rates, forwards, quotes)?.observed_at(chain.as_of()))
    }

    /// The same model, its vols observed at the instant `at` of `today`
    /// rather than at the close: tenors asked of it are then measured from
    /// that instant.
    pub fn observed_at(mut self, at: vega_domain::Timestamp) -> Self {
        self.offset_days = vega_domain::days_to_close(at);
        self
    }

    /// A model from forwards and each expiry's vol quotes (`None` where an
    /// expiry has none), in expiry order.
    pub fn from_parts(
        today: NaiveDate,
        spot: f64,
        rates: RateCurve,
        forwards: Vec<ExpiryForward>,
        quotes: Vec<Option<ExpiryQuotes>>,
    ) -> Result<Self, MarketError> {
        let mut used: Vec<(usize, ExpiryQuotes)> = quotes
            .into_iter()
            .enumerate()
            .filter_map(|(i, q)| q.filter(|q| q.quotes.quotes.len() >= 3).map(|q| (i, q)))
            .collect();
        // Drop any expiry the fit cannot take and try again.
        let surface = loop {
            let slices: Vec<ExpiryQuotes> = used.iter().map(|(_, q)| q.clone()).collect();
            match VolSurface::build(&slices) {
                Ok(surface) => break surface,
                Err(SurfaceError::NoExpiries) => return Err(MarketError::NoVols),
                Err(SurfaceError::Fit(e)) => {
                    used.remove(failed_slice(&e));
                }
            }
        };
        let expiries = forwards
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let on_surface = used.iter().find(|(j, _)| *j == i);
                ExpiryMarket {
                    expiry: f.expiry,
                    days: f.days,
                    forward: f.forward,
                    carry_yield: f.carry_yield.clone(),
                    carry_assumed: f.assumed,
                    quality: match on_surface.and_then(|_| surface.quality(f.expiry)) {
                        Some(SliceQuality::Fitted) => SurfaceQuality::Fitted,
                        Some(SliceQuality::Fallback) => SurfaceQuality::Fallback,
                        None => SurfaceQuality::Missing,
                    },
                    quotes: on_surface.map_or(0, |(_, q)| q.quotes.quotes.len()),
                }
            })
            .collect();
        Ok(Self {
            today,
            spot,
            carry: CarryCurve::of(&forwards),
            rates,
            surface,
            expiries,
            offset_days: 0.0,
        })
    }

    pub fn rates(&self) -> &RateCurve {
        &self.rates
    }

    pub fn carry(&self) -> &CarryCurve {
        &self.carry
    }

    pub fn surface(&self) -> &VolSurface {
        &self.surface
    }

    /// Every expiry of the chain, in order, on the surface or not.
    pub fn expiries(&self) -> &[ExpiryMarket] {
        &self.expiries
    }

    /// The forward to a tenor of `days`.
    pub fn forward(&self, days: f64) -> f64 {
        let years = days.max(0.0) / Expiry::DAYS_PER_YEAR;
        self.spot * ((self.rates.rate(days) - self.carry.at(days)) * years).exp()
    }
}

fn failed_slice(error: &EssviError) -> usize {
    match *error {
        EssviError::TooFewQuotes(i)
        | EssviError::BadQuote(i)
        | EssviError::Unordered(i)
        | EssviError::NoFeasibleSmile(i) => i,
    }
}

impl ImpliedVols for MarketModel {
    fn today(&self) -> NaiveDate {
        self.today
    }

    fn spot(&self) -> f64 {
        self.spot
    }

    fn vol(&self, strike: f64, days: f64) -> f64 {
        let years = days.max(0.0) / Expiry::DAYS_PER_YEAR;
        self.surface
            .at((strike / self.forward(days)).ln(), years)
            .vol
    }

    fn offset_days(&self) -> f64 {
        self.offset_days
    }
}

/// One expiry's out-of-the-money quotes as American implied vols on its
/// forward and carry, or `None` if it has expired.
/// How quoted prices are turned into vols.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Solver {
    American,
    European,
}

fn expiry_quotes(
    chain: &ChainSnapshot,
    forward: &ExpiryForward,
    stale_after: TimeDelta,
    solver: Solver,
) -> Option<ExpiryQuotes> {
    let slice = chain.slice(forward.expiry)?;
    let years = forward.expiry.years_from(chain.as_of());
    if years <= 0.0 {
        return None;
    }
    let market = Market {
        spot: chain.spot().as_f64(),
        rate: forward.rate,
        carry_yield: forward.carry_yield.value().copied().unwrap_or(0.0),
    };
    let f = forward.forward;
    let as_of = chain.as_of();
    let otm = slice
        .puts()
        .rows()
        .filter(|r| r.contract.strike.as_f64() < f)
        .map(|r| (Right::Put, r))
        .chain(
            slice
                .calls()
                .rows()
                .filter(|r| r.contract.strike.as_f64() >= f)
                .map(|r| (Right::Call, r)),
        );
    let quotes = otm
        .filter(|(_, r)| r.quote.quality(as_of, stale_after) == QuoteQuality::TwoSided)
        .filter_map(|(right, r)| {
            let strike = r.contract.strike.as_f64();
            let q = r.quote;
            let discount = (-forward.rate * years).exp();
            let vol = |price: f64| match solver {
                Solver::American => {
                    american::implied_vol(right, price, &market, strike, years, STEPS)
                        .ok()
                        .map(|s| s.vol)
                }
                Solver::European => {
                    implied_vol::implied_vol(right, price, f, strike, years, discount).ok()
                }
            };
            let mid = vol(q.mid().as_f64())?;
            let ask = vol(q.ask().as_f64())?.max(mid);
            let bid = vol(q.bid().as_f64()).unwrap_or(MIN_BID_VOL).min(mid);
            Some(VolQuote {
                log_moneyness: (strike / f).ln(),
                bid,
                ask,
                mid,
            })
        })
        .collect();
    Some(ExpiryQuotes {
        expiry: forward.expiry,
        quotes: SliceQuotes { years, quotes },
    })
}
