//! Model replay: option chains priced from the underlying's daily bars, so
//! a strategy can be backtested over years no option quotes cover
//! (docs/DESIGN.md section 10, "Model replay"). Its results are labelled
//! [`Fidelity::Synthetic`], always.
//!
//! At each day's close the replay estimates realised volatility from the
//! returns up to that close, sets implied vol to a constant multiple of it
//! (the IV-to-realised ratio), and prices a chain of monthly expiries and
//! strikes with it. Quotes are built the way the shared fixtures build
//! theirs: the mid is the model value rounded to six decimals, and bid and
//! ask sit max(minimum, relative × mid) either side, rounded to six
//! decimals, the bid floored at zero.
//!
//! Realised vol is either the root mean square of the last n daily log
//! returns, or M3-05's HAR forecast of the variance over each expiry's
//! remaining trading days, fitted on the returns up to that close. Both are
//! annualised over 252 trading days; option time is ACT/365 calendar days.
//! Nothing after a close reaches its chain.

use chrono::Datelike;
use serde::Serialize;
use vega_domain::{
    ChainEntry, ChainSnapshot, Contract, Decimal, Expiry, NaiveDate, Price, Quote, Reason, Right,
    Strike, Timestamp,
};
use vega_quant::har::{Har, HarError};

use crate::backtest::{self, BacktestError, Config, Fidelity, Report, Rule, market_close};
use crate::history::DailyBars;
use crate::pricer::{MarketPoint, OptionTerms, Pricer};

/// Trading days in a year, for annualising daily variance.
pub const TRADING_DAYS: f64 = 252.0;

/// Reason code: the first bar has no return before it.
pub const NO_RETURN: &str = "no_return";
/// Reason code: fewer returns than the trailing window.
pub const TOO_SHORT: &str = "too_short";
/// Reason code: the HAR model could not be fitted.
pub const HAR_UNFITTED: &str = "har_unfitted";
/// Reason code: the vol came out zero or not finite.
pub const NO_VOL: &str = "no_vol";
/// Reason code: a strike would be out of the range a contract can have.
pub const SPOT_OUT_OF_RANGE: &str = "spot_out_of_range";
/// Reason code: the pricer gave a value that is not a finite number.
pub const PRICING_FAILED: &str = "pricing_failed";

/// How realised volatility is estimated at a close.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RealisedVol {
    /// The root mean square of the last `days` daily log returns, the same
    /// for every expiry.
    Trailing { days: usize },
    /// M3-05's HAR forecast of the variance over each expiry's trading
    /// days, refitted at every close.
    Har,
}

/// What the replay prices with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ReplayModel {
    /// Implied vol as a multiple of realised vol.
    pub ratio: f64,
    pub realised: RealisedVol,
    /// Continuously compounded, flat.
    pub rate: f64,
    pub carry_yield: f64,
}

/// Which contracts each chain lists.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ChainGrid {
    /// How many monthly expiries (third Fridays) after the close.
    pub expiries: usize,
    /// The strike spacing; `None` picks 1, 2.5 or 5 × a power of ten at
    /// about 1% of spot.
    pub strike_step: Option<Decimal>,
    /// Strikes within spot × exp(± deviations × σ√T) of each expiry.
    pub deviations: f64,
}

impl Default for ChainGrid {
    fn default() -> Self {
        Self {
            expiries: 3,
            strike_step: None,
            deviations: 4.0,
        }
    }
}

/// How wide synthetic quotes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Spread {
    /// The half-spread as a share of mid.
    pub relative: Decimal,
    /// The smallest half-spread.
    pub minimum: Decimal,
}

impl Default for Spread {
    /// The shared fixtures' spread: max(0.01, 2% of mid) either side.
    fn default() -> Self {
        Self {
            relative: Decimal::new(2, 2),
            minimum: Decimal::new(1, 2),
        }
    }
}

impl Spread {
    /// A quote at `at` with `mid` between its bid and ask: max(minimum,
    /// relative × mid) either side, rounded to six decimals, the bid
    /// floored at zero.
    pub fn around(&self, mid: Decimal, at: Timestamp) -> Quote {
        let half = self.minimum.max(mid * self.relative);
        let bid = (mid - half).max(Decimal::ZERO).round_dp(6);
        let ask = (mid + half).round_dp(6);
        Quote::new(bid, ask, at).expect("neither side is negative")
    }

    fn valid(&self) -> bool {
        self.relative >= Decimal::ZERO && self.minimum >= Decimal::ZERO
    }
}

/// Why a replay cannot be set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReplayError {
    #[error("the IV-to-realised ratio must be finite and positive")]
    BadRatio,
    #[error("the rate and carry yield must be finite")]
    BadRates,
    #[error("a trailing window needs at least one day")]
    BadWindow,
    #[error(
        "the grid needs an expiry, a positive deviation and a positive step of at most 3 decimals"
    )]
    BadGrid,
    #[error("the spread must not be negative")]
    BadSpread,
}

/// One expiry's vols at a close.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ExpiryVol {
    pub expiry: Expiry,
    pub realised: f64,
    /// `ratio × realised`: what the chain is priced at.
    pub implied: f64,
}

/// A chain the replay priced for one close.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplayedChain {
    /// Always [`Fidelity::Synthetic`].
    pub fidelity: Fidelity,
    #[serde(skip)]
    pub snapshot: ChainSnapshot,
    pub vols: Vec<ExpiryVol>,
}

/// A close the replay could not price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedDay {
    pub date: NaiveDate,
    pub reason: Reason,
}

/// A backtest over replayed chains.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplayReport {
    /// Always [`Fidelity::Synthetic`], as is the backtest's.
    pub fidelity: Fidelity,
    pub model: ReplayModel,
    pub grid: ChainGrid,
    pub spread: Spread,
    /// Closes with no chain, in date order.
    pub skipped: Vec<SkippedDay>,
    pub backtest: Report,
}

/// Chains priced from one underlying's daily bars.
pub struct ModelReplay<'a, P> {
    bars: &'a DailyBars,
    /// Squared daily log returns: entry i is the return into bar i + 1.
    variances: Vec<f64>,
    model: ReplayModel,
    grid: ChainGrid,
    spread: Spread,
    pricer: &'a P,
}

impl<'a, P: Pricer> ModelReplay<'a, P> {
    /// A replay of `bars`, which should already be split-adjusted.
    pub fn new(
        bars: &'a DailyBars,
        model: ReplayModel,
        grid: ChainGrid,
        spread: Spread,
        pricer: &'a P,
    ) -> Result<Self, ReplayError> {
        if !(model.ratio.is_finite() && model.ratio > 0.0) {
            return Err(ReplayError::BadRatio);
        }
        if !(model.rate.is_finite() && model.carry_yield.is_finite()) {
            return Err(ReplayError::BadRates);
        }
        if model.realised == (RealisedVol::Trailing { days: 0 }) {
            return Err(ReplayError::BadWindow);
        }
        let step_ok = grid
            .strike_step
            .is_none_or(|s| s > Decimal::ZERO && s.normalize().scale() <= Strike::MAX_DECIMALS);
        if grid.expiries == 0 || !(grid.deviations.is_finite() && grid.deviations > 0.0) || !step_ok
        {
            return Err(ReplayError::BadGrid);
        }
        if !spread.valid() {
            return Err(ReplayError::BadSpread);
        }
        let variances = bars.log_returns().into_iter().map(|(_, r)| r * r).collect();
        Ok(Self {
            bars,
            variances,
            model,
            grid,
            spread,
            pricer,
        })
    }

    /// Number of closes.
    pub fn len(&self) -> usize {
        self.bars.bars().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The chain at the close of bar `index`, from bars up to it alone.
    pub fn day(&self, index: usize) -> Result<ReplayedChain, SkippedDay> {
        self.day_holding(index, &[])
    }

    /// [`Self::day`], with each of the contracts `held` that has not yet
    /// expired in the chain too, priced as the rest are at its own
    /// expiry's vol. The grid follows spot and its step changes with it
    /// (from 1 to 2.5 as spot passes 100), so a strike a trade was opened
    /// on can leave the grid while the trade is open: without this the
    /// trade could not be valued or closed.
    pub fn day_holding(
        &self,
        index: usize,
        held: &[Contract],
    ) -> Result<ReplayedChain, SkippedDay> {
        let bar = &self.bars.bars()[index];
        let skip = |code: &str| SkippedDay {
            date: bar.date,
            reason: Reason::new(code),
        };
        if index == 0 {
            return Err(skip(NO_RETURN));
        }
        let as_of = market_close(bar.date);
        let spot = bar.close;
        let s = spot.as_f64();
        let step = self.grid.strike_step.unwrap_or_else(|| auto_step(spot));
        let expiries = monthly_expiries(bar.date, self.grid.expiries);
        // Returns up to and including today's: indices 0..index.
        let known = &self.variances[..index];
        let realised = self.realised(known, bar.date, &expiries).map_err(skip)?;

        // One contract's entry, at its expiry's implied vol.
        let priced = |contract: Contract, implied: f64| -> Result<ChainEntry, SkippedDay> {
            let terms = OptionTerms {
                right: contract.right,
                style: contract.style,
                strike: contract.strike.as_f64(),
                years: contract.expiry.year_fraction(bar.date),
            };
            let point = MarketPoint {
                spot: s,
                rate: self.model.rate,
                carry_yield: self.model.carry_yield,
                vol: implied,
            };
            let value = self.pricer.value(&terms, &point);
            let quote = self
                .quote(value, as_of)
                .ok_or_else(|| skip(PRICING_FAILED))?;
            Ok(ChainEntry { contract, quote })
        };

        let mut vols = Vec::with_capacity(expiries.len());
        let mut entries = Vec::new();
        for (&expiry, &rv) in expiries.iter().zip(&realised) {
            let implied = self.model.ratio * rv;
            if !(implied.is_finite() && implied > 0.0) {
                return Err(skip(NO_VOL));
            }
            vols.push(ExpiryVol {
                expiry,
                realised: rv,
                implied,
            });
            let years = expiry.year_fraction(bar.date);
            let reach = (self.grid.deviations * implied * years.sqrt()).exp();
            let (low, high) = (s / reach, s * reach);
            let step_f = f64::try_from(step).unwrap_or(f64::NAN);
            let first = ((low / step_f).ceil() as i64).max(1);
            let last = (high / step_f).floor() as i64;
            for k in first..=last {
                let strike =
                    Strike::new(step * Decimal::from(k)).map_err(|_| skip(SPOT_OUT_OF_RANGE))?;
                for right in [Right::Call, Right::Put] {
                    let contract =
                        Contract::standard(self.bars.symbol().clone(), expiry, strike, right);
                    entries.push(priced(contract, implied)?);
                }
            }
        }
        // What a trade holds stays until it expires: on its expiry day it
        // is settled, not quoted.
        for contract in held {
            let listed = entries.iter().any(|e: &ChainEntry| &e.contract == contract);
            if listed
                || contract.expiry.date() <= bar.date
                || &contract.underlying != self.bars.symbol()
            {
                continue;
            }
            let implied = match vols.iter().find(|v| v.expiry == contract.expiry) {
                Some(vol) => vol.implied,
                // An expiry the grid no longer lists: its own vol.
                None => {
                    let rv = self
                        .realised(known, bar.date, &[contract.expiry])
                        .map_err(skip)?[0];
                    self.model.ratio * rv
                }
            };
            if !(implied.is_finite() && implied > 0.0) {
                return Err(skip(NO_VOL));
            }
            entries.push(priced(contract.clone(), implied)?);
        }
        let snapshot = ChainSnapshot::new(self.bars.symbol().clone(), as_of, spot, entries)
            .expect("one underlying, each contract once");
        Ok(ReplayedChain {
            fidelity: Fidelity::Synthetic,
            snapshot,
            vols,
        })
    }

    /// Every close's chain or the reason it has none, in date order.
    pub fn chains(&self) -> impl Iterator<Item = Result<ReplayedChain, SkippedDay>> + '_ {
        (0..self.len()).map(|i| self.day(i))
    }

    /// Backtests `rule` over the replayed chains. Closes with no chain are
    /// skipped and listed.
    pub fn backtest(
        &self,
        rule: &impl Rule,
        config: &Config,
    ) -> Result<ReplayReport, BacktestError> {
        let mut skipped = Vec::new();
        let mut index = 0;
        // Each close's chain, with what the open trade holds kept in it.
        let next = |held: &[Contract]| {
            while index < self.len() {
                let day = self.day_holding(index, held);
                index += 1;
                match day {
                    Ok(chain) => return Some(chain.snapshot),
                    Err(day) => skipped.push(day),
                }
            }
            None
        };
        let backtest = backtest::run_fed(next, Fidelity::Synthetic, rule, config)?;
        Ok(ReplayReport {
            fidelity: Fidelity::Synthetic,
            model: self.model,
            grid: self.grid,
            spread: self.spread,
            skipped,
            backtest,
        })
    }

    /// Annualised realised vol for each expiry, from `known` variances.
    fn realised(
        &self,
        known: &[f64],
        date: NaiveDate,
        expiries: &[Expiry],
    ) -> Result<Vec<f64>, &'static str> {
        match self.model.realised {
            RealisedVol::Trailing { days } => {
                if known.len() < days {
                    return Err(TOO_SHORT);
                }
                let window = &known[known.len() - days..];
                let variance = window.iter().sum::<f64>() / days as f64;
                Ok(vec![(variance * TRADING_DAYS).sqrt(); expiries.len()])
            }
            RealisedVol::Har => {
                let har = Har::fit(known).map_err(|e| match e {
                    HarError::TooShort { .. } => TOO_SHORT,
                    _ => HAR_UNFITTED,
                })?;
                Ok(expiries
                    .iter()
                    .map(|expiry| {
                        let horizon = trading_days(expiry.days_from(date));
                        let variance = har.forecast(known, horizon);
                        (variance * TRADING_DAYS / horizon as f64).sqrt()
                    })
                    .collect())
            }
        }
    }

    /// A quote around `value`, rounded to six decimals, by the spread
    /// rule, or `None` if `value` is not a finite number.
    fn quote(&self, value: f64, at: Timestamp) -> Option<Quote> {
        let mid = Decimal::try_from(value.max(0.0)).ok()?.round_dp(6);
        Some(self.spread.around(mid, at))
    }
}

/// Trading days in `days` calendar days, at 252 to 365, at least one.
pub fn trading_days(days: i64) -> usize {
    ((days as f64 * TRADING_DAYS / 365.0).round() as usize).max(1)
}

/// The third Friday of each of the first `count` months whose third Friday
/// falls after `date`.
pub fn monthly_expiries(date: NaiveDate, count: usize) -> Vec<Expiry> {
    let (mut year, mut month) = (date.year(), date.month());
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let friday = third_friday(year, month);
        if friday > date {
            out.push(Expiry::new(friday));
        }
        (year, month) = if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        };
    }
    out
}

fn third_friday(year: i32, month: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("a valid month");
    let to_friday = (4 + 7 - first.weekday().num_days_from_monday()) % 7;
    first + chrono::TimeDelta::days(i64::from(to_friday) + 14)
}

/// 1, 2.5 or 5 × a power of ten: the smallest at or above 1% of spot, and
/// never below 0.01.
pub fn auto_step(spot: Price) -> Decimal {
    let target = spot.value() / Decimal::ONE_HUNDRED;
    let mut scale = Decimal::new(1, 2);
    loop {
        for mantissa in [Decimal::ONE, Decimal::new(25, 1), Decimal::new(5, 0)] {
            let step = mantissa * scale;
            if step >= target {
                return step.normalize();
            }
        }
        scale *= Decimal::TEN;
    }
}
