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
//!
//! **Shared origins** (M11-06). The rows are not scored over the same
//! years: L1 starts in 2024, and L2 can fail to fit at an origin. So each
//! row's CRPS and log score are means over the origins every row has, the
//! rows are ranked on those, equal scores tie, and each row says how many
//! origins it shares with the best. A row's PIT histogram and KS statistic
//! are over all its own origins: calibration is the model's own affair.
//! An origin past the warm-up where a model could not be fitted is counted
//! on its row.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::historical::{FilteredHistory, HistoricalModel, TRADING_DAYS};
use vega_analytics::scoring::{Attempt, ModelRecord, Standing, board, score_attempts};
use vega_app::analysis::Distribution;
pub use vega_app::history::PriceHistory;
use vega_app::history::{Fetched, fetch};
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
    /// L2's record on the scoreboard, scored the first time it is asked for.
    l2: Arc<OnceLock<Scored>>,
}

impl LiveHistory {
    pub fn new(day: NaiveDate, prices: Stat<Arc<PriceHistory>>) -> Self {
        Self {
            day,
            prices,
            l2: Arc::default(),
        }
    }

    /// Whether it stands for a fetch that failed, to be tried again.
    pub fn failed(&self) -> bool {
        self.prices
            .reason()
            .is_some_and(|r| r.code() == HISTORY_FAILED)
    }

    /// The scoreboard on these closes: L0 at `vol` and L2, both on the
    /// forward at `rate`, best CRPS first. `None` without a history, or
    /// with one too short to hold a scored origin.
    pub fn scoreboard(&self, vol: f64, rate: f64) -> Option<Vec<ScoreRow>> {
        let prices = self.prices.value()?;
        let l2 = self
            .l2
            .get_or_init(|| score_one(Distribution::L2, prices, vol, rate))
            .clone();
        let scored = vec![score_one(Distribution::L0, prices, vol, rate), l2];
        scored
            .iter()
            .all(|row| !row.record.scores.is_empty())
            .then(|| ranked(scored))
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
    ranked(
        Distribution::ALL
            .iter()
            .map(|&distribution| score_one(distribution, &history, vol, rate))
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

/// One model's forecasts scored on `history`: the lognormal models at
/// `vol`, every model on the forward at `rate`.
fn score_one(distribution: Distribution, history: &PriceHistory, vol: f64, rate: f64) -> Scored {
    let PriceHistory {
        dates,
        closes,
        returns,
        ..
    } = history;
    let years = SCORE_HORIZON as f64 / TRADING_DAYS;
    // A forecast that was due: made, or counted as one the model could
    // not be fitted for.
    fn due(forecast: Option<Box<dyn TerminalDistribution>>) -> Attempt {
        forecast.map_or(Attempt::Unfitted, Attempt::Forecast)
    }
    let lognormal = |t: usize| -> Option<Box<dyn TerminalDistribution>> {
        let forward = closes[t] * (rate * years).exp();
        Some(Box::new(Lognormal::new(forward, vol, years).ok()?))
    };
    let historical = |t: usize| -> Option<Box<dyn TerminalDistribution>> {
        let fitted = FilteredHistory::from_returns(&returns[..t]).ok()?;
        let model = HistoricalModel::from_history(&fitted, closes[t], rate, SCORE_HORIZON).ok()?;
        let forecast = model.distribution(t as u64, SCORE_PATHS).ok()?;
        Some(Box::new(forecast))
    };
    let start = implied_history_start();
    let record = match distribution {
        Distribution::L0 => score_attempts("L0", closes, SCORE_HORIZON, |t| {
            if t < WARM_UP {
                return Attempt::NotOffered;
            }
            due(lognormal(t))
        }),
        Distribution::L1 => score_attempts("L1", closes, SCORE_HORIZON, |t| {
            if t < WARM_UP || dates[t] < start {
                return Attempt::NotOffered;
            }
            due(lognormal(t))
        }),
        Distribution::L2 => score_attempts("L2", closes, SCORE_HORIZON, |t| {
            if t < WARM_UP {
                return Attempt::NotOffered;
            }
            due(historical(t))
        }),
    };
    let record = relative(record, closes);
    let scored_from = record.scores.first().map(|s| dates[s.origin]);
    Scored {
        distribution,
        record,
        scored_from,
    }
}
