//! Price history for the offline fixtures, and the scoreboard over it.
//!
//! The fixtures' chains are synthetic, and so is their history: about ten
//! years of weekday closes ending on the chain's date at its spot, whose
//! daily variance follows a HAR process with the fixture's vol as its
//! long-run level and skewed shocks. It gives L2 something to be built
//! from and the scoreboard something to score, and is labelled synthetic
//! wherever it shows. A live underlying has neither until bars arrive
//! through the `History` port.
//!
//! **The scoreboard** scores each model's 21-trading-day forecasts on the
//! history (M3-12), at non-overlapping origins after a year of warm-up.
//! Scores are relative to the price at each origin, CRPS as a share of it
//! and log score per unit of relative price, so years when the price was
//! high do not outweigh the rest:
//!
//! - L0: the lognormal at the fixture's vol, on the forward at its rate.
//! - L1: the market-implied density of the fixture's flat surface, which
//!   is that same lognormal; implied vols exist only from February 2024, so
//!   it is scored only from there, as a real implied model would be.
//! - L2: refitted at every origin on the returns before it, then simulated.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::historical::{FilteredHistory, HistoricalModel, TRADING_DAYS};
use vega_analytics::scoring::{ModelRecord, score_model};
use vega_app::analysis::Distribution;
use vega_domain::{NaiveDate, TimeDelta, market_date};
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

/// A fixture's made-up daily history.
#[derive(Debug, Clone)]
pub struct SyntheticHistory {
    /// Weekdays, ascending; the last is the chain's date.
    pub dates: Vec<NaiveDate>,
    pub closes: Vec<f64>,
    /// ln(close[i + 1] / close[i]).
    pub returns: Vec<f64>,
    pub filtered: Arc<FilteredHistory>,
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
fn synthesise(fixture: &Fixture) -> SyntheticHistory {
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

fn history_of(fixture: &Fixture, returns: Vec<f64>) -> SyntheticHistory {
    // Closes backwards from the chain's spot.
    let mut closes = vec![fixture.chain.spot().as_f64(); HISTORY_DAYS];
    for i in (0..HISTORY_DAYS - 1).rev() {
        closes[i] = closes[i + 1] * (-returns[i]).exp();
    }
    let filtered =
        FilteredHistory::from_returns(&returns).expect("a synthetic HAR history filters cleanly");
    SyntheticHistory {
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
pub fn synthetic(fixture: &Fixture) -> Arc<SyntheticHistory> {
    static CACHE: Cache<Arc<SyntheticHistory>> = OnceLock::new();
    cached(&CACHE, fixture, |f| Arc::new(synthesise(f)))
}

/// One model's place on the scoreboard.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreRow {
    pub distribution: Distribution,
    pub record: ModelRecord,
    /// The first scored origin's date.
    pub scored_from: Option<NaiveDate>,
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
    let SyntheticHistory {
        dates,
        closes,
        returns,
        ..
    } = history.as_ref();
    let vol = fixture.market.vol;
    let rate = fixture.market.rate - fixture.market.carry_yield;
    let years = SCORE_HORIZON as f64 / TRADING_DAYS;
    let lognormal = |t: usize| -> Option<Box<dyn TerminalDistribution>> {
        let forward = closes[t] * (rate * years).exp();
        Some(Box::new(Lognormal::new(forward, vol, years).ok()?))
    };
    let start = implied_history_start();
    let mut rows: Vec<ScoreRow> = Distribution::ALL
        .iter()
        .map(|&distribution| {
            let record = match distribution {
                Distribution::L0 => score_model("L0", closes, SCORE_HORIZON, |t| {
                    (t >= WARM_UP).then(|| lognormal(t)).flatten()
                }),
                Distribution::L1 => score_model("L1", closes, SCORE_HORIZON, |t| {
                    (t >= WARM_UP && dates[t] >= start)
                        .then(|| lognormal(t))
                        .flatten()
                }),
                Distribution::L2 => score_model("L2", closes, SCORE_HORIZON, |t| {
                    if t < WARM_UP {
                        return None;
                    }
                    let fitted = FilteredHistory::from_returns(&returns[..t]).ok()?;
                    let model =
                        HistoricalModel::from_history(&fitted, closes[t], rate, SCORE_HORIZON)
                            .ok()?;
                    let forecast = model.distribution(t as u64, SCORE_PATHS).ok()?;
                    Some(Box::new(forecast) as Box<dyn TerminalDistribution>)
                }),
            };
            let record = relative(record, closes);
            let scored_from = record.scores.first().map(|s| dates[s.origin]);
            ScoreRow {
                distribution,
                record,
                scored_from,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.record.crps().value.total_cmp(&b.record.crps().value));
    rows
}
