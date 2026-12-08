//! The hedge strip and the adjustment explorer (docs/DESIGN.md section 8).
//!
//! `hedge` measures a strategy today on its source's market: Black-Scholes
//! and adjusted delta (M5-02), the no-trade band and the spot prices that
//! leave it (M5-03), the prompts that hold (M5-06), and the adjustment
//! candidates costed and ranked (M5-04). Each candidate carries the change
//! it makes to the position's P&L at the first expiry on the grid the UI
//! sends, so the UI can draw it beside the current curve; selecting one
//! pre-fills a ticket with its trades, which review must still pass.
//!
//! The market is the source's own flat vol, rate and carry, with sticky
//! strike, as the analysis's L0 uses. Entry vols are not known here, so
//! the vol-band prompt waits for the journal's entry record. A position
//! loaded from the journal brings its own profit target and loss limit
//! (M10-08): its P&L at the loaded chain's marks against them raises the
//! target and stop prompts. Anything else has neither.
//!
//! **The IV response** (M10-05). For a live underlying the adjusted delta
//! uses the response fitted on its own history ([`fitted_response`]): the
//! archive's 30-day IV against the bar history's closes, day by day, as
//! β / spot per dollar (M11-03). With no archive or no history there is
//! nothing to fit and the request's own figure is used, which the screen
//! sends as zero.
//!
//! **The scenario grid** (M5-01) is today's, on the standard axes.
//!
//! **The policy simulation** (M5-05) is its own command, [`policy`]: the
//! band replayed to the first expiry at five widths. It is slow on a live
//! chain, so it is asked for apart from the strip, and one asked for later
//! stops one still running.
//!
//! **The hedge plan** (M10-09) is a third command, [`plan`]: where adjusted
//! delta next reaches the band's edge below and above spot, and the trade
//! there, three steps a side. Unlike the strip it is drawn up on the
//! evaluation date and vol dynamics of the analysis on screen, and its
//! profit and loss is that analysis's own. It is drawn up for a proposed
//! position as well as a held one. One asked for later stops one still
//! running.

use vega_analytics::adjusted_delta::{Scaling, SpotVol, SpotVolFit, adjusted_delta, fit_dated};
use vega_analytics::adjustments::{self, Inputs, Kind, RiskModel, Valued, between};
use vega_analytics::band::{BandInputs, TriggerGrid, half_width, triggers};
use vega_analytics::dynamics::{Observed, StickyStrike, VolDynamics, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::hedge_plan::{self, Ended, PlanError, PlanInputs};
use vega_analytics::multi_expiry::{Horizon, MultiExpiryProfile, RateCurve, SurfaceMarket};
use vega_analytics::policy::{self, Policy, Tabulated};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, Pricer};
use vega_analytics::scenario::{ScenarioAxes, scenario_grid};
use vega_analytics::stats::expected_move;
use vega_app::analysis::MarketParams;
use vega_app::ports::Clock;
use vega_app::prompts::{
    ExpiryDayWarning, Lifecycle, Prompt, ShortLeg, expiry_day_warnings, prompts,
};
use vega_domain::{
    ChainSnapshot, Decimal, Expiry, Instrument, Money, NaiveDate, OccSymbol, Strategy, Symbol,
    TimeDelta, days_to_close, market_date,
};
use vega_quant::paths::{self, Gbm, PathSpec};

use crate::commands::{STALE_AFTER, Shell, resolve};
use crate::dto::{
    AnalysisSource, AnalyzeRequest, CandidateView, HedgePlanRequest, HedgePlanView, HedgeRequest,
    HedgeView, IpcError, ModelRequest, PlanSideView, PlanStepView, PolicyRowView, PolicyView,
    ScenarioView, SpotVolView, TradeRequest,
};
use crate::trading::{TradeError, check_held, permissions, strategy_and_chain};

/// Paths the explorer scores candidates on, and their seed.
pub const EXPLORER_PATHS: usize = 4000;
pub const EXPLORER_SEED: u64 = 20261130;
/// CVaR level: the worst 5%.
pub const EXPLORER_LEVEL: f64 = 0.95;

/// Paths the policy simulation replays the band on, in antithetic pairs,
/// and their seed.
pub const POLICY_PATHS: usize = 2000;
pub const POLICY_SEED: u64 = 20261203;
/// The most times the hedge is looked at on a path: once a day to the
/// first expiry, or this many times evenly spread when it is further off.
pub const POLICY_STEPS: usize = 20;
/// Prices the position is valued at for each step; paths read between
/// them. They span four standard deviations of the move to the expiry.
pub const POLICY_POINTS: usize = 41;
const POLICY_REACH: f64 = 4.0;
/// Threads the paths are replayed on. Two: the answer is the same on any
/// number, and this is not work to take the whole machine for.
const POLICY_THREADS: usize = 2;
/// The band widths simulated, as multiples of the strip's band; and after
/// them, never hedging.
pub const POLICY_WIDTHS: [f64; 4] = [0.0, 0.5, 1.0, 2.0];

fn invalid(message: impl Into<String>) -> IpcError {
    IpcError::Invalid {
        message: message.into(),
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Shares => "shares",
        Kind::RollDown => "rollDown",
        Kind::RollUp => "rollUp",
        Kind::AddLong => "addLong",
        Kind::RemoveLong => "removeLong",
        Kind::CloseHalf => "closeHalf",
        Kind::CloseAll => "closeAll",
    }
}

fn prompt_name(prompt: Prompt) -> &'static str {
    match prompt {
        Prompt::HedgeDelta => "hedgeDelta",
        Prompt::TargetReached => "targetReached",
        Prompt::StopReached => "stopReached",
        Prompt::ExpiryRisk => "expiryRisk",
        Prompt::AssignmentShortStock => "assignmentShortStock",
        Prompt::VolOutsideBand => "volOutsideBand",
    }
}

fn warning_name(warning: ExpiryDayWarning) -> &'static str {
    match warning {
        ExpiryDayWarning::ExerciseInstructionsClosed => "expiryExerciseClosed",
        ExpiryDayWarning::OpeningStopped => "expiryOpeningStopped",
        ExpiryDayWarning::LiquidationStarted => "expiryLiquidation",
    }
}

fn symbol_of(instrument: &Instrument) -> String {
    match instrument {
        Instrument::Option(c) => OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
            .map(|s| s.to_string())
            .unwrap_or_else(|_| format!("{c:?}")),
        Instrument::Shares(symbol) => symbol.to_string(),
    }
}

fn decimal(text: Decimal) -> f64 {
    text.try_into().unwrap_or(f64::NAN)
}

/// The hedge strip and explorer for `request`'s strategy, valued as its
/// analysis is: on a live chain the market model's surface, each expiry's
/// carry and the Leisen–Reimer tree; on an offline fixture its stated vol,
/// rate and carry in closed form.
pub fn hedge<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
) -> Result<HedgeView, IpcError> {
    match measure(shell, request, &Want::Strip)? {
        Measured::Strip(view) => Ok(*view),
        _ => unreachable!("the strip was asked for"),
    }
}

/// The hedge plan for `request`'s strategy (M10-09): from spot, down and
/// up, the prices at which adjusted delta reaches the band's edge and the
/// trade at each, on the evaluation date and vol dynamics of
/// `request.analysis`.
///
/// Asking supersedes every plan asked for before: one still being drawn
/// up stops before its next step with [`IpcError::Superseded`].
pub fn plan<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgePlanRequest,
) -> Result<HedgePlanView, IpcError> {
    plan_as(shell, request, shell.begin_plan(), &|_| {})
}

/// [`plan`] under a number already taken with [`Shell::begin_plan`], with
/// `progress` told how many steps have been searched for as each search is
/// about to start.
pub fn plan_as<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgePlanRequest,
    ticket: u64,
    progress: &dyn Fn(usize),
) -> Result<HedgePlanView, IpcError> {
    let hedge = HedgeRequest {
        source: request.analysis.source.clone(),
        grid: Vec::new(),
        cost: request.cost,
        risk_aversion: request.risk_aversion,
        spot_vol_per_dollar: request.spot_vol_per_dollar,
        hard_to_borrow: request.hard_to_borrow,
        position: None,
    };
    let want = Want::Plan {
        analysis: &request.analysis,
        ticket,
        progress,
    };
    match measure(shell, &hedge, &want)? {
        Measured::Plan(view) => Ok(*view),
        _ => unreachable!("the plan was asked for"),
    }
}

/// The policy simulation for `request`'s strategy on the market its strip
/// is measured on: the strip's band at half, one and two times its width,
/// rehedging at every look, and never hedging, each replayed over
/// [`POLICY_PATHS`] paths to the first expiry.
///
/// Asking supersedes every simulation asked for before: one still running
/// stops at its next step with [`IpcError::Superseded`].
pub fn policy<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
) -> Result<PolicyView, IpcError> {
    policy_watched(shell, request, &|_| {})
}

/// [`policy`], with `progress` told each step as its prices are about to
/// be valued.
pub fn policy_watched<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
    progress: &dyn Fn(usize),
) -> Result<PolicyView, IpcError> {
    let ticket = shell.begin_policy();
    match measure(shell, request, &Want::Policy { ticket, progress })? {
        Measured::Policy(view) => Ok(view),
        _ => unreachable!("the simulation was asked for"),
    }
}

/// What to measure on the position's market.
enum Want<'a> {
    Strip,
    Policy {
        ticket: u64,
        progress: &'a dyn Fn(usize),
    },
    Plan {
        /// The analysis on screen: its evaluation date and vol dynamics
        /// are the plan's.
        analysis: &'a AnalyzeRequest,
        ticket: u64,
        progress: &'a dyn Fn(usize),
    },
}

enum Measured {
    Strip(Box<HedgeView>),
    Policy(PolicyView),
    Plan(Box<HedgePlanView>),
}

/// The IV response fitted for `underlying` on the days before `today`: the
/// archive's 30-day IV, by the method today's figure uses, against the
/// closes of the history held for `today`. `None` with no archive, no
/// history loaded, or nothing in common to fit.
pub fn fitted_response<K: Clock, A>(
    shell: &Shell<K, A>,
    underlying: &Symbol,
    chain: &std::sync::Arc<ChainSnapshot>,
) -> Option<SpotVolFit> {
    let today = market_date(chain.as_of());
    let history = shell.history_on(underlying, today)?;
    let prices = history.prices.value()?;
    let closes: Vec<(NaiveDate, f64)> = prices
        .dates
        .iter()
        .copied()
        .zip(prices.closes.iter().copied())
        .filter(|(day, _)| *day < today)
        .collect();
    let method = shell.live_baseline(underlying, chain).iv_method;
    let vols: Vec<(NaiveDate, Option<f64>)> = shell
        .archive()?
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .atm_iv_series(underlying, method)
        .ok()?
        .into_iter()
        .filter(|(day, _)| *day < today)
        .collect();
    fit_dated(&closes, &vols).ok()
}

fn measure<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
    want: &Want<'_>,
) -> Result<Measured, IpcError> {
    if !(request.cost.is_finite() && request.cost >= 0.0) {
        return Err(invalid("the hedging cost must be zero or more"));
    }
    if !(request.risk_aversion.is_finite() && request.risk_aversion > 0.0) {
        return Err(invalid("risk aversion must be positive"));
    }
    let (strategy, chain) = strategy_and_chain(shell, &request.source)?;
    // The strip and the simulation measure today with every contract
    // keeping its vol; the plan follows the analysis on screen.
    let resolved = match want {
        Want::Plan { analysis, .. } => resolve(shell, analysis)?,
        Want::Strip | Want::Policy { .. } => resolve(
            shell,
            &AnalyzeRequest {
                source: request.source.clone(),
                evaluate_days: 0,
                model: ModelRequest::default(),
            },
        )?,
    };
    let market = resolved.request.market;
    let chosen: Box<dyn VolDynamics> = match want {
        Want::Plan { .. } => resolved.request.model.vol_dynamics.model(),
        Want::Strip | Want::Policy { .. } => Box::new(StickyStrike),
    };
    let dynamics = chosen.as_ref();
    let entry = match want {
        Want::Plan { .. } => vega_app::analysis::entry_cost(&resolved.request, &chain)?,
        Want::Strip | Want::Policy { .. } => Money::ZERO,
    };
    let Some(front) = strategy.expiries().first().copied() else {
        return Err(invalid("there are no options to hedge"));
    };
    // To the minute: on the front expiry's own day there are still the
    // hours to its close to hedge over.
    let years = front.years_from(chain.as_of());
    if years <= 0.0 {
        return Err(invalid("the front expiry has passed"));
    }
    let fitted = match &request.source {
        AnalysisSource::Live { .. } => fitted_response(shell, strategy.underlying(), &chain),
        AnalysisSource::Fixture { .. } => None,
    };
    let position = Position {
        strategy: &strategy,
        chain: &chain,
        market,
        front,
        years,
        fitted,
        entry,
        evaluate_on: resolved
            .request
            .evaluate_on
            .unwrap_or_else(|| market_date(chain.as_of())),
    };
    match &resolved.request.market_model {
        Some(model) => {
            let surface = SurfaceMarket {
                rates: model.rates(),
                carry: model.carry(),
                vols: model.as_ref(),
                dynamics,
            };
            strip(
                shell,
                request,
                &position,
                surface,
                LeisenReimer::default(),
                false,
                want,
            )
        }
        None => {
            let rates = RateCurve::flat(market.rate).map_err(|e| invalid(e.to_string()))?;
            let carry = CarryCurve::flat(market.carry_yield);
            let vol = market.vol;
            let flat = VolFn {
                today: market_date(chain.as_of()),
                spot: chain.spot().as_f64(),
                vol: move |_: f64, _: f64| vol,
            };
            let vols = Observed {
                vols: &flat,
                offset_days: days_to_close(chain.as_of()),
            };
            let surface = SurfaceMarket {
                rates: &rates,
                carry: &carry,
                vols: &vols,
                dynamics,
            };
            strip(shell, request, &position, surface, BlackScholes, true, want)
        }
    }
}

/// The move to `front` the expiry prompts measure a short strike against:
/// M0-12's expected move, from the chain's own straddle and strangles. Only
/// when its quotes are missing is it the lognormal one-sigma, spot · σ · √T,
/// which on F3 overstates it (5.61 against 3.99).
pub fn front_expected_move(chain: &ChainSnapshot, front: Expiry, vol: f64, years: f64) -> f64 {
    expected_move(chain, front, STALE_AFTER)
        .value()
        .map(|m| m.amount.as_f64())
        .unwrap_or(chain.spot().as_f64() * vol * years.sqrt())
}

/// What is being hedged, and the figures its analysis ran on.
struct Position<'a> {
    strategy: &'a Strategy,
    chain: &'a ChainSnapshot,
    market: MarketParams,
    front: Expiry,
    /// Years to the front expiry.
    years: f64,
    /// The IV response fitted for the underlying, if one could be.
    fitted: Option<SpotVolFit>,
    /// What the position cost to enter, for the plan's profit and loss.
    entry: Money,
    /// The date the plan is drawn up for.
    evaluate_on: NaiveDate,
}

/// Whether short shares are not a practical hedge: the broker's own record
/// of the stock when it has been read, and the request's word besides.
fn is_hard_to_borrow<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
    strategy: &Strategy,
) -> bool {
    request.hard_to_borrow
        || shell
            .trading()
            .asset(strategy.underlying())
            .is_some_and(|asset| !asset.borrowable())
}

/// The strip and explorer on `surface`, every option priced by `pricer`.
/// With `exact`, candidates are scored at every terminal price in closed
/// form; otherwise their horizon values are read [`between`] points.
fn strip<K: Clock, A, P: Pricer + Copy>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
    position: &Position<'_>,
    surface: SurfaceMarket<'_>,
    pricer: P,
    exact: bool,
    want: &Want<'_>,
) -> Result<Measured, IpcError> {
    let Position {
        strategy,
        chain,
        market,
        front,
        years,
        fitted,
        ..
    } = *position;
    let today = market_date(chain.as_of());
    let spot = chain.spot().as_f64();
    let vol = market.vol;

    // The archive's IV is the 30-day one, so the fitted response is the
    // 30-day response, scaled to each expiry as the request's is.
    let response = match &fitted {
        Some(fit) => fit.response(spot, Scaling::TenorScaled),
        None => SpotVol {
            per_dollar: request.spot_vol_per_dollar,
            scaling: Scaling::TenorScaled,
        },
    };
    if let Want::Plan {
        ticket, progress, ..
    } = *want
    {
        let drawn = Drawn {
            surface,
            pricer,
            response,
            ticket,
            progress,
        };
        return draw_plan(shell, request, position, &drawn).map(|v| Measured::Plan(Box::new(v)));
    }
    let profile = MultiExpiryProfile::new(strategy, Money::ZERO, surface, pricer)
        .map_err(|e| invalid(e.to_string()))?;
    let now = profile.now();
    let greeks = now.greeks_at(spot);
    let deltas = adjusted_delta(&greeks, &response);
    let band = half_width(&BandInputs {
        cost: request.cost,
        risk_aversion: request.risk_aversion,
        spot,
        gamma: greeks.net.gamma_shares_per_dollar,
        rate: market.rate,
        years,
    });
    if let Want::Policy { ticket, progress } = *want {
        let simulated = Simulated {
            profile: &profile,
            now: &now,
            response,
            band,
            cost: request.cost,
            today,
        };
        return simulate_policy(shell, position, &simulated, ticket, progress)
            .map(Measured::Policy);
    }
    let found = triggers(
        |s| adjusted_delta(&now.greeks_at(s), &response).adjusted,
        spot,
        band,
        &TriggerGrid::around(spot),
    );

    let hard_to_borrow = is_hard_to_borrow(shell, request, strategy);
    // What the market prices as the move to the front expiry (M0-12); the
    // lognormal one-sigma only when its quotes are missing.
    let expected = front_expected_move(chain, front, vol, years);

    // A position loaded from the journal is watched against its own target
    // and limit, at its own P&L; a P&L that is not known raises neither.
    let standing = request
        .position
        .and_then(|id| crate::positions::standing(shell, id))
        .and_then(|s| s.pnl.map(|pnl| (pnl, s.exits)));
    let (pnl, exits) = standing.unwrap_or_default();

    let state = Lifecycle {
        adjusted_delta: deltas.adjusted,
        band_half_width: band,
        pnl,
        profit_target: exits.target,
        loss_limit: exits.limit,
        spot,
        expected_move: expected,
        front_expiry: Some((front, front.days_from(today))),
        shorts: strategy
            .legs()
            .iter()
            .filter(|l| !l.quantity.is_long())
            .filter_map(|l| match &l.instrument {
                Instrument::Option(c) => Some(ShortLeg {
                    right: c.right,
                    strike: c.strike.as_f64(),
                    expiry: c.expiry,
                }),
                Instrument::Shares(_) => None,
            })
            .collect(),
        hard_to_borrow,
        vols: Vec::new(),
    };

    // The explorer adjusts a position the account holds, and nothing else:
    // a proposed strategy or an offline fixture gets the measures alone.
    let holdings = shell.trading().holdings();
    let held = match &request.source {
        AnalysisSource::Fixture { .. } => Err(TradeError::OfflineSource),
        AnalysisSource::Live { .. } => holdings.legs().and_then(|legs| check_held(strategy, legs)),
    };
    let explorer_note = held.as_ref().err().map(|why| match why {
        TradeError::OfflineSource => {
            "Adjustments are for positions the account holds; this is an offline fixture.".into()
        }
        TradeError::NotHeld { .. } => {
            "Adjustments are for positions the account holds; this one is proposed, not held."
                .into()
        }
        other => other.to_string(),
    });
    let candidates = match held {
        Err(_) => Vec::new(),
        Ok(()) => adjustments::candidates(&Inputs {
            position: strategy,
            chain,
            delta_shares: deltas.adjusted,
            borrowable: !hard_to_borrow,
            permissions: permissions(&holdings, strategy.underlying()),
            fill: Decimal::new(5, 1),
            share_half_spread: Decimal::new(1, 2),
        })
        .map_err(|e| invalid(e.to_string()))?,
    };
    let model = RiskModel {
        market: surface,
        horizon: front.date(),
        vol,
        rate: market.rate,
        carry_yield: market.carry_yield,
        years,
        seed: EXPLORER_SEED,
        paths: EXPLORER_PATHS,
        level: EXPLORER_LEVEL,
    };
    let (before, ranked) = if exact {
        adjustments::rank(strategy, candidates, &model)
    } else {
        // Valued as the strip is: this pricer, from the moment the chain
        // was read to the front expiry's close.
        adjustments::rank_by(strategy, candidates, &model, &|held, terminals| {
            let profile = MultiExpiryProfile::new(held, Money::ZERO, surface, pricer)
                .expect("today's market is valid");
            let at = profile
                .at(front.date())
                .expect("the front expiry is a valid horizon");
            Valued {
                now: profile.now().value_at(spot),
                at_horizon: between(|s| at.value_at(s), terminals),
            }
        })
    };

    // Each candidate's change to the P&L at the front expiry, on the grid.
    let at_front = profile
        .at(front.date())
        .map_err(|e| invalid(e.to_string()))?;
    let change = |result: Option<&Strategy>, cash: f64| -> Result<Vec<f64>, IpcError> {
        let after: Vec<f64> = match result {
            None => vec![0.0; request.grid.len()],
            Some(result) => {
                let profile = MultiExpiryProfile::new(result, Money::ZERO, surface, pricer)
                    .map_err(|e| invalid(e.to_string()))?;
                let at = profile
                    .at(front.date())
                    .map_err(|e| invalid(e.to_string()))?;
                request.grid.iter().map(|&s| at.value_at(s)).collect()
            }
        };
        Ok(request
            .grid
            .iter()
            .zip(after)
            .map(|(&s, v)| v - at_front.value_at(s) - cash)
            .collect())
    };

    let candidates = ranked
        .iter()
        .map(|scored| {
            let c = &scored.candidate;
            Ok(CandidateView {
                kind: kind_name(c.kind).into(),
                label: c.label.clone(),
                trades: c
                    .trades
                    .iter()
                    .map(|(instrument, n)| TradeRequest {
                        symbol: symbol_of(instrument),
                        quantity: i32::try_from(*n).unwrap_or(i32::MAX),
                    })
                    .collect(),
                cash: c.cash.normalize().to_string(),
                friction: c.friction.normalize().to_string(),
                cvar: scored.risk.cvar,
                cvar_reduction: scored.cvar_reduction,
                per_dollar: scored.per_dollar.is_finite().then_some(scored.per_dollar),
                change: change(c.result.as_ref(), decimal(c.cash))?,
            })
        })
        .collect::<Result<Vec<_>, IpcError>>()?;

    let grid = scenario_grid(&now, spot, ScenarioAxes::standard());
    Ok(Measured::Strip(Box::new(HedgeView {
        spot_vol: fitted.map(|fit| SpotVolView {
            beta: fit.beta,
            raw: fit.raw,
            days: u32::try_from(fit.changes).unwrap_or(u32::MAX),
            shrinkage: fit.weight,
            per_dollar: fit.per_dollar(spot),
        }),
        scenarios: ScenarioView {
            spot_moves: grid.axes.spot_moves,
            iv_shocks: grid.axes.iv_shocks,
            spots: grid.spots,
            values: grid.values,
            current: grid.current,
        },
        delta: deltas.black_scholes,
        adjusted_delta: deltas.adjusted,
        half_width: band,
        trigger_below: found.below,
        trigger_above: found.above,
        // The afternoon's warnings go by the clock, not by when the chain
        // was read: a chain a few minutes old must not hold one back.
        prompts: prompts(&state)
            .into_iter()
            .map(prompt_name)
            .chain(
                expiry_day_warnings(shell.clock().now(), strategy.expiries())
                    .into_iter()
                    .map(warning_name),
            )
            .map(str::to_string)
            .collect(),
        cvar_before: before.cvar,
        candidates,
        explorer_note,
        hard_to_borrow,
    })))
}

/// How the plan is drawn up: the market and pricer the position is valued
/// with, the IV response, and the number it was asked under.
struct Drawn<'a, P> {
    surface: SurfaceMarket<'a>,
    pricer: P,
    response: SpotVol,
    ticket: u64,
    progress: &'a dyn Fn(usize),
}

fn ended_name(ended: Ended) -> &'static str {
    match ended {
        Ended::Complete => "complete",
        Ended::NoCrossing => "noCrossing",
        Ended::NoGamma => "noGamma",
        Ended::NoTrade => "noTrade",
        Ended::Closed => "closed",
    }
}

/// The hedge plan on the evaluation date. The band is M5-03's from the
/// position's gamma at spot on that date and the time then left to the
/// front expiry: on today's date, with every contract keeping its vol, it
/// is the strip's. Option candidates are ranked as the explorer ranks them,
/// over the time left from that date.
fn draw_plan<K: Clock, A, P: Pricer + Copy>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
    position: &Position<'_>,
    drawn: &Drawn<'_, P>,
) -> Result<HedgePlanView, IpcError> {
    let Position {
        strategy,
        chain,
        market,
        front,
        years,
        entry,
        evaluate_on,
        ..
    } = *position;
    let Drawn {
        surface,
        pricer,
        response,
        ticket,
        progress,
    } = *drawn;
    let today = market_date(chain.as_of());
    let spot = chain.spot().as_f64();
    let profile = MultiExpiryProfile::new(strategy, Money::ZERO, surface, pricer)
        .map_err(|e| invalid(e.to_string()))?;
    let at = hedge_plan::evaluated(&profile, evaluate_on).map_err(|e| invalid(e.to_string()))?;
    let greeks = at.greeks_at(spot);
    let left = (years - (evaluate_on - today).num_days() as f64 / 365.0).max(0.0);
    let band = half_width(&BandInputs {
        cost: request.cost,
        risk_aversion: request.risk_aversion,
        spot,
        gamma: greeks.net.gamma_shares_per_dollar,
        rate: market.rate,
        years: left,
    });
    let hard_to_borrow = is_hard_to_borrow(shell, request, strategy);
    let holdings = shell.trading().holdings();
    let inputs = PlanInputs {
        position: strategy,
        entry_cost: entry,
        chain,
        evaluate_on,
        response,
        half_width: band,
        cost: request.cost,
        borrowable: !hard_to_borrow,
        permissions: permissions(&holdings, strategy.underlying()),
        fill: Decimal::new(5, 1),
        share_half_spread: Decimal::new(1, 2),
        risk: RiskModel {
            market: surface,
            horizon: front.date(),
            vol: market.vol,
            rate: market.rate,
            carry_yield: market.carry_yield,
            years: left,
            seed: EXPLORER_SEED,
            paths: EXPLORER_PATHS,
            level: EXPLORER_LEVEL,
        },
    };
    let searched = std::cell::Cell::new(0);
    let plan = hedge_plan::plan(&inputs, pricer, &|| {
        progress(searched.get());
        searched.set(searched.get() + 1);
        shell.latest_plan() == ticket
    })
    .map_err(|e| match e {
        PlanError::Stopped => IpcError::Superseded,
        PlanError::Profile(e) => invalid(e.to_string()),
    })?;
    let side = |side: hedge_plan::Side| PlanSideView {
        steps: side
            .steps
            .into_iter()
            .map(|step| PlanStepView {
                price: step.price,
                change: step.change,
                delta: step.delta,
                delta_after: step.delta_after,
                kind: kind_name(step.trade.kind).into(),
                label: step.trade.label,
                trades: step
                    .trade
                    .trades
                    .iter()
                    .map(|(instrument, n)| TradeRequest {
                        symbol: symbol_of(instrument),
                        quantity: i32::try_from(*n).unwrap_or(i32::MAX),
                    })
                    .collect(),
                cost: step.cost,
                pnl: step.pnl,
            })
            .collect(),
        ended: ended_name(side.ended).into(),
    };
    Ok(HedgePlanView {
        spot,
        evaluated_on: evaluate_on.to_string(),
        adjusted_delta: adjusted_delta(&greeks, &response).adjusted,
        half_width: band,
        hard_to_borrow,
        below: side(plan.below),
        above: side(plan.above),
    })
}

/// What the simulation replays: the position's profile, its measures today
/// and the band they give.
struct Simulated<'a, 'p, P> {
    profile: &'p MultiExpiryProfile<'p, P>,
    now: &'a Horizon<'p, P>,
    response: SpotVol,
    band: f64,
    cost: f64,
    today: NaiveDate,
}

/// The band at each width over paths to the front expiry. The paths are
/// geometric Brownian motion at the market's vol, drifting at the rate
/// less the carry, as the explorer's terminal prices do. The position is
/// valued, and its adjusted delta taken, at [`POLICY_POINTS`] prices for
/// each step; `progress` hears of each step, and a later simulation's
/// ticket stops this one there.
fn simulate_policy<K, A, P: Pricer + Copy>(
    shell: &Shell<K, A>,
    position: &Position<'_>,
    simulated: &Simulated<'_, '_, P>,
    ticket: u64,
    progress: &dyn Fn(usize),
) -> Result<PolicyView, IpcError> {
    let Position {
        chain,
        market,
        front,
        years,
        ..
    } = *position;
    let Simulated {
        profile,
        now,
        response,
        band,
        cost,
        today,
    } = *simulated;
    let spot = chain.spot().as_f64();
    // One look a day to the expiry, or `POLICY_STEPS` spread evenly; on
    // the expiry's own day, one at the start.
    let days = front.days_from(today).max(0) as usize;
    let steps = days.clamp(1, POLICY_STEPS);
    let day_of = |step: usize| today + TimeDelta::days((step * days / steps) as i64);
    let later = (1..=steps)
        .map(|step| profile.at(day_of(step)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| invalid(e.to_string()))?;

    let reach = POLICY_REACH * market.vol * years.sqrt();
    let range = (spot * (-reach).exp(), spot * reach.exp());
    let mut told = None;
    let table = Tabulated::build(steps, range, POLICY_POINTS, |step, s| {
        if told != Some(step) {
            told = Some(step);
            progress(step);
            if shell.latest_policy() != ticket {
                return None;
            }
        }
        let horizon = if step == 0 { now } else { &later[step - 1] };
        // Nothing is hedged at the end, so no delta is needed there.
        let delta = if step == steps {
            0.0
        } else {
            adjusted_delta(&horizon.greeks_at(s), &response).adjusted
        };
        Some((horizon.value_at(s), delta))
    })
    .ok_or(IpcError::Superseded)?;

    let spec = PathSpec {
        paths: POLICY_PATHS,
        steps,
        years,
        seed: POLICY_SEED,
        antithetic: true,
    };
    let model = Gbm {
        spot,
        drift: market.rate - market.carry_yield,
        vol: market.vol,
    };
    let paths =
        paths::simulate(&model, &spec, POLICY_THREADS).map_err(|e| invalid(e.to_string()))?;
    let widths = POLICY_WIDTHS
        .iter()
        .map(|multiple| Some(multiple * band))
        .chain([None]);
    let mut unhedged = None;
    let mut rows = Vec::new();
    for width in widths {
        if shell.latest_policy() != ticket {
            return Err(IpcError::Superseded);
        }
        let rule = Policy {
            half_width: width.unwrap_or(f64::INFINITY),
            cost,
        };
        let result = policy::simulate(&table, &paths, &rule, POLICY_THREADS);
        unhedged = Some(result.unhedged);
        rows.push(PolicyRowView {
            half_width: width,
            mean_cost: result.mean_cost,
            hedged_mean: result.hedged.mean,
            hedged_variance: result.hedged.variance,
            trades: result.trades as f64 / POLICY_PATHS as f64,
        });
    }
    let unhedged = unhedged.expect("five widths were simulated");
    Ok(PolicyView {
        paths: POLICY_PATHS as u32,
        steps: steps as u32,
        unhedged_mean: unhedged.mean,
        unhedged_variance: unhedged.variance,
        half_width: band,
        rows,
    })
}
