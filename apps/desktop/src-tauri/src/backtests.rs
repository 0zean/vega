//! The history view (M11-08): a rule replayed over an underlying's past,
//! and the journal's closed trades against what the screen predicted.
//!
//! **The replay** is M6-02's model replay: there are no past option quotes
//! to be had, so each close's chain is priced from the closes before it,
//! at an implied vol of a constant multiple of the trailing realised vol.
//! The multiple is today's: the vol the strategy is analysed at over the
//! realised vol of the last [`REALISED_DAYS`] closes. Every result is
//! labelled [`FidelityView::Synthetic`].
//!
//! **The rule** is the strategy on screen, restated so that it can be
//! opened on any day: each option leg keeps its right, its quantity, its
//! strike as a share of spot and its expiry's distance from the first
//! expiry. It is opened when flat at the first close at which a listed
//! expiry is `entry_dte` days away or, the calendar being what it is, up
//! to [`ENTRY_WINDOW`] days nearer; and closed by M6-01's exits.
//!
//! **A run** is one command. It tells `progress` how far it is, and stops
//! at its next close with [`IpcError::Superseded`] once another run is
//! asked for or [`cancel`] is called.
//!
//! **The journal's report** scores the POP stored with each closed
//! strategy's founding order against its profit at the horizon, which the
//! journal knows only for a trade held to it.

use serde::Deserialize;
use vega_analytics::backtest::{
    self, Config, ExitPlan, ExitReason, Fidelity, Position, Report, Rule,
};
use vega_analytics::history::DailyBars;
use vega_analytics::journal::{self, Calibration, ClosedTrade};
use vega_analytics::pricer::BlackScholes;
use vega_analytics::replay::{
    ChainGrid, ModelReplay, RealisedVol, ReplayModel, Spread, TRADING_DAYS,
};
use vega_app::ports::Clock;
use vega_domain::{
    Bar, ChainSnapshot, Contract, Decimal, Expiry, Instrument, Leg, Money, NaiveDate, Price,
    Quantity, Right, Strategy, Timestamp, market_date,
};

use crate::commands::{Shell, resolve};
use crate::dto::{
    AnalysisSource, AnalyzeRequest, BacktestProgress, BacktestRequest, BacktestTradeView,
    BacktestView, CalibrationRowView, CalibrationView, FidelityView, IpcError, JournalReportView,
    LegView, ModelRequest,
};
use crate::history::synthetic;
use crate::payload::decode_message;
use crate::positions::ledger;
use crate::trading::strategy_and_chain;

/// Closes the trailing realised vol is taken over.
pub const REALISED_DAYS: usize = 20;

/// How many days nearer than `entry_dte` an expiry may be and still be
/// opened: monthly expiries are a day of the week, so the day one is
/// exactly `entry_dte` away may be a weekend or a holiday.
pub const ENTRY_WINDOW: i64 = 7;

fn invalid(message: impl Into<String>) -> IpcError {
    IpcError::Invalid {
        message: message.into(),
    }
}

fn data(message: impl Into<String>) -> IpcError {
    IpcError::Data {
        message: message.into(),
    }
}

fn text(amount: Money) -> String {
    amount.amount().normalize().to_string()
}

/// One leg of the strategy, as it is opened on any day.
#[derive(Debug, Clone, PartialEq)]
enum ShapeLeg {
    Option {
        right: Right,
        quantity: Quantity,
        /// Strike over spot.
        moneyness: Decimal,
        /// Days from the first expiry to this leg's.
        after_front: i64,
    },
    Shares {
        quantity: Quantity,
    },
}

/// The strategy on screen, opened `entry_dte` days out and closed by
/// `exits`.
struct Timed {
    legs: Vec<ShapeLeg>,
    entry_dte: i64,
    exits: ExitPlan,
}

impl Timed {
    fn of(strategy: &Strategy, spot: Price, entry_dte: i64, exits: ExitPlan) -> Option<Self> {
        let front = strategy.expiries().first().copied()?;
        let legs = strategy
            .legs()
            .iter()
            .map(|leg| match &leg.instrument {
                Instrument::Option(contract) => ShapeLeg::Option {
                    right: contract.right,
                    quantity: leg.quantity,
                    moneyness: contract.strike.value() / spot.value(),
                    after_front: contract.expiry.days_from(front.date()),
                },
                Instrument::Shares(_) => ShapeLeg::Shares {
                    quantity: leg.quantity,
                },
            })
            .collect();
        Some(Self {
            legs,
            entry_dte,
            exits,
        })
    }

    /// The furthest any leg's expiry is from the day it is opened.
    fn reach(&self) -> i64 {
        let furthest = self.legs.iter().map(|leg| match leg {
            ShapeLeg::Option { after_front, .. } => *after_front,
            ShapeLeg::Shares { .. } => 0,
        });
        self.entry_dte + furthest.max().unwrap_or(0)
    }
}

impl Rule for Timed {
    fn enter(&self, snapshot: &ChainSnapshot) -> Option<Strategy> {
        let today = market_date(snapshot.as_of());
        let front = snapshot
            .expiries()
            .filter(|expiry| {
                let days = expiry.days_from(today);
                days <= self.entry_dte && days > self.entry_dte - ENTRY_WINDOW
            })
            .max()?;
        let spot = snapshot.spot().value();
        let legs = self
            .legs
            .iter()
            .map(|leg| match leg {
                ShapeLeg::Shares { quantity } => {
                    Some(Leg::shares(snapshot.underlying().clone(), *quantity))
                }
                ShapeLeg::Option {
                    right,
                    quantity,
                    moneyness,
                    after_front,
                } => {
                    let wanted = front.date() + chrono::TimeDelta::days(*after_front);
                    let expiry: Expiry = snapshot
                        .expiries()
                        .min_by_key(|e| (e.date() - wanted).num_days().abs())?;
                    let target = spot * moneyness;
                    let contract: &Contract = snapshot
                        .slice(expiry)?
                        .side(*right)
                        .rows()
                        .min_by_key(|row| (row.contract.strike.value() - target).abs())?
                        .contract;
                    Some(Leg::option(contract.clone(), *quantity))
                }
            })
            .collect::<Option<Vec<Leg>>>()?;
        // Two legs that land on one contract are not the strategy asked
        // for: nothing is opened that day.
        let distinct = legs
            .iter()
            .map(|leg| &leg.instrument)
            .collect::<std::collections::HashSet<_>>()
            .len();
        if distinct != legs.len() {
            return None;
        }
        Strategy::new(legs).ok()
    }

    fn exit(&self, position: &Position<'_>, _: &ChainSnapshot) -> Option<ExitReason> {
        self.exits.check(position)
    }
}

/// The request's exits, or why they are not a rule.
fn exits_of(request: &BacktestRequest) -> Result<ExitPlan, IpcError> {
    if request.entry_dte == 0 {
        return Err(invalid("the entry must be at least one day out"));
    }
    if request
        .exit_dte
        .is_some_and(|days| days >= request.entry_dte)
    {
        return Err(invalid(
            "the days-to-expiry exit must be nearer than the entry",
        ));
    }
    let profit_target = match request.profit_target {
        None => None,
        Some(share) if share.is_finite() && share > 0.0 => Some(
            Decimal::try_from(share)
                .map_err(|_| invalid("the profit target is not a number"))?
                .round_dp(4),
        ),
        Some(_) => return Err(invalid("the profit target must be above zero")),
    };
    Ok(ExitPlan {
        profit_target,
        stop_loss: None,
        days_to_expiry: request.exit_dte.map(i64::from),
    })
}

/// The closes the replay runs over: `(date, close)`, oldest first.
fn closes<K: Clock, A>(
    shell: &Shell<K, A>,
    source: &AnalysisSource,
    chain: &ChainSnapshot,
) -> Result<Vec<(NaiveDate, f64)>, IpcError> {
    let prices = match source {
        AnalysisSource::Fixture { fixture, .. } => {
            let fixture = shell
                .fixtures()
                .get(fixture)
                .ok_or_else(|| IpcError::NotFound {
                    name: fixture.clone(),
                })?;
            synthetic(fixture)
        }
        AnalysisSource::Live { .. } => {
            let underlying = chain.underlying();
            let held = shell
                .history_on(underlying, market_date(chain.as_of()))
                .ok_or_else(|| data(format!("No price history is loaded for {underlying}.")))?;
            match held.prices {
                vega_domain::Stat::Value(prices) => prices,
                vega_domain::Stat::Unavailable(why) => {
                    return Err(data(format!(
                        "{underlying}'s price history cannot be used ({}).",
                        why.code()
                    )));
                }
            }
        }
    };
    Ok(prices
        .dates
        .iter()
        .copied()
        .zip(prices.closes.iter().copied())
        .collect())
}

fn bars_of(chain: &ChainSnapshot, closes: &[(NaiveDate, f64)]) -> Result<DailyBars, IpcError> {
    let unusable = || data("The price history has a close that is not a price.");
    let bars = closes
        .iter()
        .map(|&(date, close)| {
            let close = Decimal::try_from(close)
                .map_err(|_| unusable())?
                .round_dp(4);
            let p = Price::new(close).map_err(|_| unusable())?;
            if close <= Decimal::ZERO {
                return Err(unusable());
            }
            Bar::new(date, p, p, p, p, Decimal::ZERO).map_err(|_| unusable())
        })
        .collect::<Result<Vec<_>, _>>()?;
    DailyBars::new(chain.underlying().clone(), bars).map_err(|_| unusable())
}

/// The annualised vol of the last [`REALISED_DAYS`] returns of `closes`.
fn trailing_realised(closes: &[(NaiveDate, f64)]) -> Option<f64> {
    let tail = closes.get(closes.len().checked_sub(REALISED_DAYS + 1)?..)?;
    let sum: f64 = tail
        .windows(2)
        .map(|pair| (pair[1].1 / pair[0].1).ln().powi(2))
        .sum();
    let vol = (sum / REALISED_DAYS as f64 * TRADING_DAYS).sqrt();
    (vol.is_finite() && vol > 0.0).then_some(vol)
}

/// The rule of `request` replayed over its underlying's history.
///
/// Asking supersedes every run asked for before: one still going stops at
/// its next close with [`IpcError::Superseded`].
pub fn backtest<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &BacktestRequest,
) -> Result<BacktestView, IpcError> {
    backtest_watched(shell, request, &|_| {})
}

/// [`backtest`], with `progress` told how many closes are done each time
/// that number passes another hundredth of the whole, and once at the end.
pub fn backtest_watched<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &BacktestRequest,
    progress: &dyn Fn(BacktestProgress),
) -> Result<BacktestView, IpcError> {
    let ticket = shell.begin_backtest();
    let exits = exits_of(request)?;
    let (strategy, chain) = strategy_and_chain(shell, &request.source)?;
    let market = resolve(
        shell,
        &AnalyzeRequest {
            source: request.source.clone(),
            evaluate_days: 0,
            model: ModelRequest::default(),
        },
    )?
    .request
    .market;
    let rule = Timed::of(&strategy, chain.spot(), i64::from(request.entry_dte), exits)
        .ok_or_else(|| invalid("a rule needs an option leg: there is no expiry to enter before"))?;

    let mut closes = closes(shell, &request.source, &chain)?;
    if let Some(days) = request.lookback_days {
        let keep = closes.len().saturating_sub(days as usize);
        closes.drain(..keep);
    }
    if closes.len() <= REALISED_DAYS + 1 {
        return Err(data(
            "The price history is too short to replay: it needs more than a month of closes.",
        ));
    }
    let realised = trailing_realised(&closes);
    let ratio = match realised {
        Some(realised) if market.vol.is_finite() && market.vol > 0.0 => market.vol / realised,
        _ => 1.0,
    };
    let bars = bars_of(&chain, &closes)?;
    // Monthly expiries, enough of them to hold the furthest leg.
    let expiries = usize::try_from(rule.reach() / 28 + 2)
        .unwrap_or(3)
        .clamp(3, 12);
    let model = ReplayModel {
        ratio,
        realised: RealisedVol::Trailing {
            days: REALISED_DAYS,
        },
        rate: market.rate,
        carry_yield: market.carry_yield,
    };
    let grid = ChainGrid {
        expiries,
        ..ChainGrid::default()
    };
    let replay = ModelReplay::new(&bars, model, grid, Spread::default(), &BlackScholes)
        .map_err(|e| data(format!("The history cannot be replayed: {e}.")))?;

    let total = replay.len();
    let (mut index, mut skipped, mut stopped) = (0_usize, 0_u32, false);
    let tell = |done: usize| {
        progress(BacktestProgress {
            done: done as u32,
            total: total as u32,
        });
    };
    let next = |held: &[Contract]| {
        while index < total {
            if shell.latest_backtest() != ticket {
                stopped = true;
                return None;
            }
            if index * 100 / total != (index + 1) * 100 / total || index == 0 {
                tell(index);
            }
            let day = replay.day_holding(index, held);
            index += 1;
            match day {
                Ok(chain) => return Some(chain.snapshot),
                Err(_) => skipped += 1,
            }
        }
        None
    };
    let report = backtest::run_fed(next, Fidelity::Synthetic, &rule, &Config::default())
        .map_err(|e| data(format!("The replay failed: {e}.")))?;
    if stopped {
        return Err(IpcError::Superseded);
    }
    tell(total);

    let (first, last) = (closes[0].0, closes[closes.len() - 1].0);
    Ok(view_of(
        &report,
        Replayed {
            underlying: chain.underlying().to_string(),
            from: first,
            to: last,
            days: total as u32,
            skipped,
            ratio,
        },
    ))
}

/// Stops the run in hand, if there is one.
pub fn cancel<K, A>(shell: &Shell<K, A>) {
    shell.begin_backtest();
}

/// What a run was over.
struct Replayed {
    underlying: String,
    from: NaiveDate,
    to: NaiveDate,
    days: u32,
    skipped: u32,
    ratio: f64,
}

fn day(at: Timestamp) -> String {
    market_date(at).to_string()
}

fn view_of(report: &Report, replayed: Replayed) -> BacktestView {
    let summary = &report.summary;
    let trades = report
        .trades
        .iter()
        .map(|trade| BacktestTradeView {
            entered: day(trade.entered),
            exited: trade.exit.as_ref().map(|exit| day(exit.at)),
            reason: trade.exit.as_ref().map(|exit| {
                match exit.reason {
                    ExitReason::ProfitTarget => "profitTarget",
                    ExitReason::StopLoss => "stopLoss",
                    ExitReason::DaysToExpiry => "daysToExpiry",
                    ExitReason::Signal => "signal",
                    ExitReason::Expiry => "expiry",
                }
                .to_string()
            }),
            approximate: trade.exit.as_ref().is_some_and(|exit| exit.approximate),
            legs: trade
                .legs
                .iter()
                .map(|leg| LegView::of(&leg.instrument, leg.quantity.get()))
                .collect(),
            entry_cost: text(trade.entry_cost),
            pnl: match (&trade.exit, &trade.open_pnl) {
                (Some(exit), _) => Some(text(exit.pnl)),
                (None, Some(vega_domain::Stat::Value(pnl))) => Some(text(*pnl)),
                _ => None,
            },
        })
        .collect();
    let closed = summary.closed;
    let could_not_enter = report
        .decisions
        .iter()
        .filter(|d| matches!(d.action, backtest::Action::CouldNotEnter { .. }))
        .count();
    BacktestView {
        fidelity: match report.fidelity {
            Fidelity::Quoted => FidelityView::Quoted,
            Fidelity::TradeBased => FidelityView::TradeBased,
            Fidelity::Synthetic => FidelityView::Synthetic,
        },
        underlying: replayed.underlying,
        from: replayed.from.to_string(),
        to: replayed.to.to_string(),
        days: replayed.days,
        skipped: replayed.skipped,
        ratio: replayed.ratio,
        realised_days: REALISED_DAYS as u32,
        closed: closed as u32,
        wins: summary.wins as u32,
        win_rate: (closed > 0).then(|| summary.wins as f64 / closed as f64),
        average_pnl: (closed > 0).then(|| {
            text(Money::new(
                (summary.total_pnl.amount() / Decimal::from(closed)).round_dp(2),
            ))
        }),
        total_pnl: text(summary.total_pnl),
        best: summary.best.map(text),
        worst: summary.worst.map(text),
        max_drawdown: text(summary.max_drawdown),
        could_not_exit: summary.could_not_exit as u32,
        could_not_enter: could_not_enter as u32,
        caveats: summary.caveats.clone(),
        trades,
    }
}

/// What the journal needs of the analysis stored with an order.
#[derive(Deserialize)]
struct Shown {
    pop: f64,
    /// `YYYY-MM-DD`.
    horizon: String,
}

fn calibration_view(table: &Calibration) -> CalibrationView {
    CalibrationView {
        rows: table
            .rows
            .iter()
            .map(|row| CalibrationRowView {
                predicted: row.predicted,
                realised: row.realised,
                count: row.count as u32,
            })
            .collect(),
        brier: table.brier,
    }
}

/// The journal's closed strategies against the POP shown at entry (M6-04).
///
/// A strategy is closed once every leg nets to zero. Its POP is that of
/// the analysis stored with the order that founded it, and is scored
/// against its realised profit only when its last fill was on or after
/// that analysis's horizon: closed sooner, what it would have made at the
/// horizon is not known, and it is counted in `closed_early` instead.
pub fn journal_report<K: Clock, A>(shell: &Shell<K, A>) -> Result<JournalReportView, IpcError> {
    let journal = shell
        .journal()
        .ok_or_else(|| data("No journal is open, so no trades are recorded."))?;
    let unreadable =
        |e: crate::journal::JournalError| data(format!("The journal could not be read: {e}"));
    let (mut closed, mut no_forecast, mut closed_early, mut unpriced) =
        (Vec::new(), 0_u32, 0_u32, 0_u32);
    {
        let journal = journal.lock().unwrap_or_else(|p| p.into_inner());
        for strategy in journal.strategies().map_err(unreadable)? {
            if strategy.position.is_some() {
                continue;
            }
            let Some(ledger) = ledger(&strategy.lots) else {
                unpriced += 1;
                continue;
            };
            let pnl = ledger.realised();
            let shown: Option<Shown> = journal
                .entry_analysis(strategy.id)
                .map_err(unreadable)?
                .and_then(|bytes| decode_message(&bytes).ok())
                .map(|(shown, _)| shown);
            let last_fill = strategy
                .lots
                .iter()
                .map(|lot| lot.at_ns)
                .max()
                .map(|ns| market_date(chrono::DateTime::from_timestamp_nanos(ns)));
            let horizon = shown
                .as_ref()
                .and_then(|s| NaiveDate::parse_from_str(&s.horizon, "%Y-%m-%d").ok());
            let held_to_horizon = matches!((last_fill, horizon), (Some(d), Some(h)) if d >= h);
            match &shown {
                None => no_forecast += 1,
                Some(_) if !held_to_horizon => closed_early += 1,
                Some(_) => {}
            }
            closed.push(ClosedTrade {
                pop: shown.as_ref().map(|s| s.pop),
                p50: None,
                pnl,
                horizon_pnl: held_to_horizon.then_some(pnl),
                target_first: None,
            });
        }
    }
    let report = journal::report(&closed)
        .map_err(|e| data(format!("The journal's forecasts cannot be scored: {e}")))?;
    Ok(JournalReportView {
        trades: report.trades as u32,
        wins: report.wins as u32,
        realised_pnl: text(report.realised_pnl),
        pop: calibration_view(&report.pop),
        p50: calibration_view(&report.p50),
        no_forecast,
        closed_early,
        unpriced,
    })
}
