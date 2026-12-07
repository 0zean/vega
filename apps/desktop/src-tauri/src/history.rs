//! Price history, and the scoreboard over it.
//!
//! **Fixtures.** The fixtures' chains are synthetic, and so is their
//! history: about ten years of weekday closes ending on the chain's date
//! at its spot, whose daily variance follows a HAR process with the
//! fixture's vol as its long-run level and skewed shocks. It gives L2
//! something to be built from and the scoreboard something to score, and
//! is labelled synthetic wherever it shows.
//!
//! **Live underlyings** (plan unit M10-02). Daily bars and splits come
//! through the `History` port, are kept as traded in the bar cache
//! (`crate::bars`), and are adjusted and filtered by
//! `vega_app::history::price_history`. The history of an underlying is its
//! closes before the chain's own date, so no day in it is still trading.
//! It is fetched once per underlying per day: the first analysis of the
//! day asks for the days since the cache's last, and the rest read what
//! the shell holds.
//!
//! **The scoreboard** scores each model's 21-trading-day forecasts on the
//! history (M3-12), at non-overlapping origins after a year of warm-up.
//! Scores are relative to the price at each origin, CRPS as a share of it
//! and log score per unit of relative price, so years when the price was
//! high do not outweigh the rest:
//!
//! - L0: the lognormal at one vol, on the forward at one rate: the
//!   fixture's own, or for a live underlying the vol the analysis is drawn
//!   with today and the rate table's rate with no carry. Today's vol at
//!   every past origin is not what L0 would have said then; it is what the
//!   fixtures' boards do, and M11 is where the boards compare like with
//!   like.
//! - L1: the market-implied density of the fixture's flat surface, which
//!   is that same lognormal; implied vols exist only from February 2024, so
//!   it is scored only from there, as a real implied model would be. A
//!   live underlying has no past surfaces to score, so no L1 row.
//! - L2: refitted at every origin on the returns before it, then simulated.
//! - L3 (M11-09): at each origin, the implied lognormal with its vol
//!   rescaled to that origin's HAR forecast, pooled with that origin's L2
//!   as the analysis pools them. Implied-based, so scored from February
//!   2024 as L1 is, and like L1 it has no row for a live underlying.
//! - L4 (M11-09), for an underlying marked a volatility ETP: refitted at
//!   every origin on the closes up to it, then simulated.
//!
//! **The default model** (M11-09). L3 is an underlying's default only when
//! M11-06's gate says so on this board: enough origins shared with L0 and
//! a Diebold-Mariano statistic past its critical value. Otherwise L0 is.
//!
//! **Shared origins** (M11-06). The rows are not scored over the same
//! years: L1 starts in 2024, and L2 can fail to fit at an origin. So each
//! row's CRPS and log score are means over the origins every row has, the
//! rows are ranked on those, equal scores tie, and each row says how many
//! origins it shares with the best. A row's PIT histogram and KS statistic
//! are over all its own origins: calibration is the model's own affair.
//! An origin past the warm-up where a model could not be fitted is counted
//! on its row.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use vega_analytics::calibrated::{Gate, GateDecision, Pool};
use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::etp::{self, EtpFit};
use vega_analytics::historical::{FilteredHistory, Historical, HistoricalModel, TRADING_DAYS};
use vega_analytics::scoring::{Attempt, ModelRecord, Standing, board, score_attempts};
use vega_app::analysis::{Distribution, L3_IMPLIED_WEIGHT, is_volatility_etp};
pub use vega_app::history::PriceHistory;
use vega_app::history::{Fetched, etp_fit, fetch};
use vega_app::ports::{History, PortError};
use vega_domain::{NaiveDate, Stat, Symbol, TimeDelta, market_date};
use vega_quant::har::{Har, MONTH};
use vega_quant::paths::Normals;

use crate::fixtures::Fixture;

/// Weekdays of history per fixture.
pub const HISTORY_DAYS: usize = 2_700;
/// The scoreboard's forecast horizon, in trading days.
pub const SCORE_HORIZON: usize = 21;
/// Trading days before the first origin, so L2 has a year to fit on.
pub const WARM_UP: usize = 252;
/// Paths per L2 forecast on the scoreboard.
const SCORE_PATHS: usize = 2_000;

/// The day option bars, and so implied vols, begin.
pub fn implied_history_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, 2, 1).expect("a valid date")
}

/// Reason code: the bars could not be fetched or read. The next analysis
/// asks again.
pub const HISTORY_FAILED: &str = "history_failed";

/// A history source the shell can hold without naming its type.
pub trait BarSource: Send + Sync {
    /// `symbol`'s bars from `from` to `to` and all its splits, as
    /// `vega_app::history::fetch` asks for them.
    fn fetch<'a>(
        &'a self,
        symbol: &'a Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Pin<Box<dyn Future<Output = Result<Fetched, PortError>> + Send + 'a>>;
}

impl<H: History + Send + Sync> BarSource for H {
    fn fetch<'a>(
        &'a self,
        symbol: &'a Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Pin<Box<dyn Future<Output = Result<Fetched, PortError>> + Send + 'a>> {
        Box::pin(fetch(self, symbol, from, to))
    }
}

/// A live underlying's history as the shell holds it for one day.
#[derive(Debug, Clone)]
pub struct LiveHistory {
    /// The chain date it was built for: its closes are the days before.
    pub day: NaiveDate,
    pub prices: Stat<Arc<PriceHistory>>,
    /// Whose it is, when that is known: what marks it a volatility ETP.
    underlying: Option<Symbol>,
    /// L2's record on the scoreboard, scored the first time it is asked for.
    l2: Arc<OnceLock<Scored>>,
    /// L4's, for a volatility ETP.
    l4: Arc<OnceLock<Scored>>,
    /// L4 fitted to the closes, the first time it is asked for.
    etp: Arc<OnceLock<Stat<Arc<EtpFit>>>>,
}

impl LiveHistory {
    pub fn new(day: NaiveDate, prices: Stat<Arc<PriceHistory>>) -> Self {
        Self {
            day,
            prices,
            underlying: None,
            l2: Arc::default(),
            l4: Arc::default(),
            etp: Arc::default(),
        }
    }

    /// The history of `underlying`.
    pub fn of(underlying: &Symbol, day: NaiveDate, prices: Stat<Arc<PriceHistory>>) -> Self {
        Self {
            underlying: Some(underlying.clone()),
            ..Self::new(day, prices)
        }
    }

    fn volatility_etp(&self) -> bool {
        self.underlying.as_ref().is_some_and(is_volatility_etp)
    }

    /// L4 fitted to these closes, or why there is none: the underlying is
    /// not marked a volatility ETP, or its history's own reason.
    pub fn etp(&self) -> Stat<Arc<EtpFit>> {
        self.etp
            .get_or_init(|| match &self.underlying {
                Some(underlying) => etp_fit(underlying, &self.prices),
                None => Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
            })
            .clone()
    }

    /// Whether it stands for a fetch that failed, to be tried again.
    pub fn failed(&self) -> bool {
        self.prices
            .reason()
            .is_some_and(|r| r.code() == HISTORY_FAILED)
    }

    /// The scoreboard on these closes: L0 at `vol` and L2, both on the
    /// forward at `rate`, and L4 for a volatility ETP it could be scored
    /// for, best CRPS first. `None` without a history, or with one too
    /// short to hold a scored origin.
    pub fn scoreboard(&self, vol: f64, rate: f64) -> Option<Vec<ScoreRow>> {
        let prices = self.prices.value()?;
        let forecasts = Forecasts::on(prices, vol, rate);
        let l2 = self
            .l2
            .get_or_init(|| forecasts.score(Distribution::L2))
            .clone();
        let mut scored = vec![forecasts.score(Distribution::L0), l2];
        if !scored.iter().all(|row| !row.record.scores.is_empty()) {
            return None;
        }
        if self.volatility_etp() {
            let l4 = self
                .l4
                .get_or_init(|| forecasts.score(Distribution::L4))
                .clone();
            if !l4.record.scores.is_empty() {
                scored.push(l4);
            }
        }
        Some(ranked(scored))
    }
}

/// Whether M11-06's gate makes L3 the default on `rows`, and on what: the
/// decision of [`Gate::default`] between L0's record and L3's. `None`
/// where the board has no L3 row.
pub fn gate(rows: &[ScoreRow]) -> Option<GateDecision> {
    let record = |level: Distribution| {
        rows.iter()
            .find(|row| row.distribution == level)
            .map(|row| &row.record)
    };
    Some(Gate::default().decide(record(Distribution::L0)?, record(Distribution::L3)?))
}

/// The model an underlying's analysis starts on: L3 where [`gate`] says
/// so, and otherwise L0.
pub fn default_distribution(rows: &[ScoreRow]) -> Distribution {
    match gate(rows) {
        Some(decision) if decision.candidate_is_default => Distribution::L3,
        _ => Distribution::L0,
    }
}

/// `days` weekdays ending on `last`.
fn weekdays(last: NaiveDate, days: usize) -> Vec<NaiveDate> {
    use chrono::Datelike;
    let mut out = Vec::with_capacity(days);
    let mut day = last;
    while out.len() < days {
        if day.weekday().number_from_monday() <= 5 {
            out.push(day);
        }
        day -= TimeDelta::days(1);
    }
    out.reverse();
    out
}

/// The history of `fixture`: deterministic, from a seed of its own.
///
/// The seed is the first, counting up from the fixture's own, whose last
/// month's variance is within a factor of 1.5 of the long-run level. A
/// history that happens to end in a storm or a lull would make the
/// fixture's L2 show that accident instead of the model's shape; on a live
/// underlying, whatever the last month was is the point.
fn synthesise(fixture: &Fixture) -> PriceHistory {
    let vol = fixture.market.vol;
    let long_run = vol * vol / TRADING_DAYS;
    let base = fixture
        .id
        .bytes()
        .fold(20261129_u64, |h, b| h * 31 + u64::from(b));
    let returns = (0..)
        .map(|k| simulate_returns(fixture, base + k))
        .find(|r| {
            let last = r[r.len() - MONTH..].iter().map(|x| x * x).sum::<f64>() / MONTH as f64;
            (long_run / 1.5..=long_run * 1.5).contains(&last)
        })
        .expect("some seed ends in an ordinary month");
    history_of(fixture, returns)
}

/// `HISTORY_DAYS - 1` daily returns of a HAR process at the fixture's vol.
fn simulate_returns(fixture: &Fixture, seed: u64) -> Vec<f64> {
    let vol = fixture.market.vol;
    let long_run = vol * vol / TRADING_DAYS;
    let process = Har {
        intercept: 0.10 * long_run,
        daily: 0.35,
        weekly: 0.30,
        monthly: 0.25,
    };
    // UVXY's big moves are up, an index's down.
    let skew = if fixture.id == "uvxy" { 0.2 } else { -0.2 };
    let mut normals = Normals::new(seed, 0);
    let mut rv = vec![long_run; MONTH];
    let mut returns = Vec::with_capacity(HISTORY_DAYS + 500);
    while returns.len() < HISTORY_DAYS - 1 + 500 {
        let n = normals.next_normal();
        let shock = (n + skew * (n * n - 1.0)) / (1.0 + 2.0 * skew * skew).sqrt();
        let r = process.next(&rv).sqrt() * shock;
        rv.push(r * r);
        returns.push(r);
    }
    returns.split_off(500)
}

fn history_of(fixture: &Fixture, returns: Vec<f64>) -> PriceHistory {
    // Closes backwards from the chain's spot.
    let mut closes = vec![fixture.chain.spot().as_f64(); HISTORY_DAYS];
    for i in (0..HISTORY_DAYS - 1).rev() {
        closes[i] = closes[i + 1] * (-returns[i]).exp();
    }
    let filtered =
        FilteredHistory::from_returns(&returns).expect("a synthetic HAR history filters cleanly");
    PriceHistory {
        dates: weekdays(market_date(fixture.chain.as_of()), HISTORY_DAYS),
        closes,
        returns,
        filtered: Arc::new(filtered),
    }
}

/// Values built once per fixture per process.
type Cache<T> = OnceLock<Mutex<HashMap<&'static str, T>>>;

/// Built once per fixture per process.
fn cached<T: Clone>(
    cache: &'static Cache<T>,
    fixture: &Fixture,
    make: impl FnOnce(&Fixture) -> T,
) -> T {
    let map = cache.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(found) = map
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(fixture.id)
    {
        return found.clone();
    }
    let made = make(fixture);
    map.lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(fixture.id, made.clone());
    made
}

/// `fixture`'s synthetic history.
pub fn synthetic(fixture: &Fixture) -> Arc<PriceHistory> {
    static CACHE: Cache<Arc<PriceHistory>> = OnceLock::new();
    cached(&CACHE, fixture, |f| Arc::new(synthesise(f)))
}

/// L4 fitted to `fixture`'s synthetic history, where its underlying is
/// marked a volatility ETP.
pub fn synthetic_etp(fixture: &Fixture) -> Stat<Arc<EtpFit>> {
    static CACHE: Cache<Stat<Arc<EtpFit>>> = OnceLock::new();
    cached(&CACHE, fixture, |f| {
        etp_fit(f.chain.underlying(), &Stat::Value(synthetic(f)))
    })
}

/// One model's forecasts scored, before it is set beside the others.
#[derive(Debug, Clone, PartialEq)]
struct Scored {
    distribution: Distribution,
    record: ModelRecord,
    scored_from: Option<NaiveDate>,
}

/// One model's place on the scoreboard.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreRow {
    pub distribution: Distribution,
    /// Every origin the model was scored on, and those it could not be
    /// fitted at.
    pub record: ModelRecord,
    /// The first scored origin's date.
    pub scored_from: Option<NaiveDate>,
    /// Its rank and scores on the origins every row has.
    pub standing: Standing,
    /// How many origins that is: the same on every row of a board.
    pub common: usize,
}

/// Every model scored on `fixture`'s history, best CRPS first.
pub fn scoreboard(fixture: &Fixture) -> Arc<Vec<ScoreRow>> {
    static CACHE: Cache<Arc<Vec<ScoreRow>>> = OnceLock::new();
    cached(&CACHE, fixture, |f| Arc::new(score(f)))
}

/// `record` in units of the price at each origin: CRPS scales with the
/// price, and a density per $1 becomes one per unit of relative price.
fn relative(mut record: ModelRecord, closes: &[f64]) -> ModelRecord {
    for s in &mut record.scores {
        let price = closes[s.origin];
        s.crps /= price;
        s.log_score += price.ln();
        s.outcome /= price;
    }
    record
}

fn score(fixture: &Fixture) -> Vec<ScoreRow> {
    let history = synthetic(fixture);
    let vol = fixture.market.vol;
    let rate = fixture.market.rate - fixture.market.carry_yield;
    let forecasts = Forecasts::on(&history, vol, rate);
    let marked = is_volatility_etp(fixture.chain.underlying());
    ranked(
        Distribution::ALL
            .iter()
            .filter(|level| **level != Distribution::L4 || marked)
            .map(|&level| forecasts.score(level))
            .collect(),
    )
}

/// A board of records scored elsewhere, set beside each other as a
/// fixture's or a live underlying's are.
pub fn board_of(records: Vec<(Distribution, ModelRecord)>) -> Vec<ScoreRow> {
    ranked(
        records
            .into_iter()
            .map(|(distribution, record)| Scored {
                distribution,
                record,
                scored_from: None,
            })
            .collect(),
    )
}

/// The rows, best CRPS on their common origins first.
fn ranked(scored: Vec<Scored>) -> Vec<ScoreRow> {
    let records: Vec<&ModelRecord> = scored.iter().map(|s| &s.record).collect();
    let board = board(&records);
    board
        .standings
        .iter()
        .map(|standing| {
            let Scored {
                distribution,
                record,
                scored_from,
            } = scored[standing.index].clone();
            ScoreRow {
                distribution,
                record,
                scored_from,
                standing: *standing,
                common: board.common,
            }
        })
        .collect()
}

/// L3 at one origin of a board: the implied lognormal at the forecast
/// vol, pooled with L2 as the analysis pools them.
struct Calibrated {
    implied: Lognormal,
    historical: Historical,
}

impl Calibrated {
    fn pool(&self) -> Pool<'_> {
        Pool::new(vec![
            (
                L3_IMPLIED_WEIGHT,
                &self.implied as &dyn TerminalDistribution,
            ),
            (
                1.0 - L3_IMPLIED_WEIGHT,
                &self.historical as &dyn TerminalDistribution,
            ),
        ])
        .expect("two components at fixed weights")
    }
}

impl TerminalDistribution for Calibrated {
    fn pdf(&self, x: f64) -> f64 {
        self.pool().pdf(x)
    }

    fn cdf(&self, x: f64) -> f64 {
        self.pool().cdf(x)
    }

    fn sf(&self, x: f64) -> f64 {
        self.pool().sf(x)
    }

    fn quantile(&self, p: f64) -> f64 {
        self.pool().quantile(p)
    }

    fn mean(&self) -> f64 {
        self.pool().mean()
    }

    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        self.pool().sample(seed, n)
    }
}

/// L2 at one origin, and the vol its history forecasts over the horizon.
type Fitted = Option<(f64, Historical)>;

/// Every model's forecasts on one history: the lognormal models at `vol`,
/// every model on the forward at `rate`.
struct Forecasts<'a> {
    history: &'a PriceHistory,
    vol: f64,
    rate: f64,
    /// L2 by origin, fitted once for its own row and for L3's.
    fitted: RefCell<HashMap<usize, Fitted>>,
}

impl<'a> Forecasts<'a> {
    fn on(history: &'a PriceHistory, vol: f64, rate: f64) -> Self {
        Self {
            history,
            vol,
            rate,
            fitted: RefCell::default(),
        }
    }

    fn years() -> f64 {
        SCORE_HORIZON as f64 / TRADING_DAYS
    }

    fn lognormal(&self, t: usize, vol: f64) -> Option<Lognormal> {
        let forward = self.history.closes[t] * (self.rate * Self::years()).exp();
        Lognormal::new(forward, vol, Self::years()).ok()
    }

    /// L2 refitted on the returns before origin `t`, then simulated.
    fn historical(&self, t: usize) -> Fitted {
        if let Some(held) = self.fitted.borrow().get(&t) {
            return held.clone();
        }
        let PriceHistory {
            closes, returns, ..
        } = self.history;
        let made = (|| {
            let fitted = FilteredHistory::from_returns(&returns[..t]).ok()?;
            let variance: f64 = fitted.forecast_variances(SCORE_HORIZON).iter().sum();
            let model =
                HistoricalModel::from_history(&fitted, closes[t], self.rate, SCORE_HORIZON).ok()?;
            let forecast = model.distribution(t as u64, SCORE_PATHS).ok()?;
            Some(((variance / Self::years()).sqrt(), forecast))
        })();
        self.fitted.borrow_mut().insert(t, made.clone());
        made
    }

    /// L3 at origin `t`: what `vega_app::analysis` builds, where the
    /// implied distribution is the lognormal at `vol`, whose rescaling is
    /// the lognormal at the forecast vol.
    fn calibrated(&self, t: usize) -> Option<Calibrated> {
        let (forecast_vol, historical) = self.historical(t)?;
        Some(Calibrated {
            implied: self.lognormal(t, forecast_vol)?,
            historical,
        })
    }

    /// L4 refitted on the closes up to origin `t`, then simulated.
    fn etp(&self, t: usize) -> Option<impl TerminalDistribution + use<>> {
        let logs: Vec<f64> = self.history.closes[..=t].iter().map(|c| c.ln()).collect();
        let fit = etp::fit(&logs, 1.0 / etp::TRADING_DAYS).ok()?;
        fit.model
            .distribution(SCORE_HORIZON, SCORE_PATHS, t as u64)
            .ok()
    }

    /// One model's forecasts scored.
    fn score(&self, distribution: Distribution) -> Scored {
        let PriceHistory { dates, closes, .. } = self.history;
        // A forecast that was due: made, or counted as one the model could
        // not be fitted for.
        fn due<D: TerminalDistribution + 'static>(forecast: Option<D>) -> Attempt {
            match forecast {
                Some(forecast) => Attempt::Forecast(Box::new(forecast)),
                None => Attempt::Unfitted,
            }
        }
        let start = implied_history_start();
        // Implied-based models are scored only where implied vols exist.
        let offered =
            |t: usize| t >= WARM_UP && (!distribution.implied_based() || dates[t] >= start);
        let name = match distribution {
            Distribution::L0 => "L0",
            Distribution::L1 => "L1",
            Distribution::L2 => "L2",
            Distribution::L3 => "L3",
            Distribution::L4 => "L4",
        };
        let record = score_attempts(name, closes, SCORE_HORIZON, |t| {
            if !offered(t) {
                return Attempt::NotOffered;
            }
            match distribution {
                Distribution::L0 | Distribution::L1 => due(self.lognormal(t, self.vol)),
                Distribution::L2 => due(self.historical(t).map(|(_, forecast)| forecast)),
                Distribution::L3 => due(self.calibrated(t)),
                Distribution::L4 => due(self.etp(t)),
            }
        });
        let record = relative(record, closes);
        let scored_from = record.scores.first().map(|s| dates[s.origin]);
        Scored {
            distribution,
            record,
            scored_from,
        }
    }
}
