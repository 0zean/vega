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
//! strike, as the analysis's L0 uses. Entry vols and a profit target are
//! not known here, so the vol-band and target prompts wait for the
//! journal's entry record.

use vega_analytics::adjusted_delta::{Scaling, SpotVol, adjusted_delta};
use vega_analytics::adjustments::{self, Inputs, Kind, RiskModel, Valued};
use vega_analytics::band::{BandInputs, TriggerGrid, half_width, triggers};
use vega_analytics::dynamics::{Observed, StickyStrike, VolFn};
use vega_analytics::forward::CarryCurve;
use vega_analytics::multi_expiry::{MultiExpiryProfile, RateCurve, SurfaceMarket};
use vega_analytics::pricer::{BlackScholes, LeisenReimer, Pricer};
use vega_analytics::stats::expected_move;
use vega_app::analysis::MarketParams;
use vega_app::ports::Clock;
use vega_app::prompts::{
    ExpiryDayWarning, Lifecycle, Prompt, ShortLeg, expiry_day_warnings, prompts,
};
use vega_domain::{
    ChainSnapshot, Decimal, Expiry, Instrument, Money, OccSymbol, Strategy, days_to_close,
    market_date,
};

use crate::commands::{STALE_AFTER, Shell, resolve};
use crate::dto::{
    AnalysisSource, AnalyzeRequest, CandidateView, HedgeRequest, HedgeView, IpcError, ModelRequest,
    TradeRequest,
};
use crate::trading::{TradeError, check_held, permissions, strategy_and_chain};

/// Paths the explorer scores candidates on, and their seed.
pub const EXPLORER_PATHS: usize = 4000;
pub const EXPLORER_SEED: u64 = 20261130;
/// CVaR level: the worst 5%.
pub const EXPLORER_LEVEL: f64 = 0.95;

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

/// Points the at-horizon value is priced at when positions are valued on a
/// tree; the terminal prices are read between them.
const VALUE_POINTS: usize = 129;

/// The hedge strip and explorer for `request`'s strategy, valued as its
/// analysis is: on a live chain the market model's surface, each expiry's
/// carry and the Leisen–Reimer tree; on an offline fixture its stated vol,
/// rate and carry in closed form.
pub fn hedge<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &HedgeRequest,
) -> Result<HedgeView, IpcError> {
    if !(request.cost.is_finite() && request.cost >= 0.0) {
        return Err(invalid("the hedging cost must be zero or more"));
    }
    if !(request.risk_aversion.is_finite() && request.risk_aversion > 0.0) {
        return Err(invalid("risk aversion must be positive"));
    }
    let (strategy, chain) = strategy_and_chain(shell, &request.source)?;
    let resolved = resolve(
        shell,
        &AnalyzeRequest {
            source: request.source.clone(),
            evaluate_days: 0,
            model: ModelRequest::default(),
        },
    )?;
    let market = resolved.request.market;
    let Some(front) = strategy.expiries().first().copied() else {
        return Err(invalid("there are no options to hedge"));
    };
    // To the minute: on the front expiry's own day there are still the
    // hours to its close to hedge over.
    let years = front.years_from(chain.as_of());
    if years <= 0.0 {
        return Err(invalid("the front expiry has passed"));
    }
    let position = Position {
        strategy: &strategy,
        chain: &chain,
        market,
        front,
        years,
    };
    match &resolved.request.market_model {
        Some(model) => {
            let surface = SurfaceMarket {
                rates: model.rates(),
                carry: model.carry(),
                vols: model.as_ref(),
                dynamics: &StickyStrike,
            };
            strip(
                shell,
                request,
                &position,
                surface,
                LeisenReimer::default(),
                false,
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
                dynamics: &StickyStrike,
            };
            strip(shell, request, &position, surface, BlackScholes, true)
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
}

/// `value` at each of `at`, read linearly between [`VALUE_POINTS`] points
/// spanning them: a tree is priced a hundred-odd times, not once a path.
fn between(value: impl Fn(f64) -> f64, at: &[f64]) -> Vec<f64> {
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
) -> Result<HedgeView, IpcError> {
    let Position {
        strategy,
        chain,
        market,
        front,
        years,
    } = *position;
    let today = market_date(chain.as_of());
    let spot = chain.spot().as_f64();
    let vol = market.vol;

    let profile = MultiExpiryProfile::new(strategy, Money::ZERO, surface, pricer)
        .map_err(|e| invalid(e.to_string()))?;
    let now = profile.now();
    let response = SpotVol {
        per_dollar: request.spot_vol_per_dollar,
        scaling: Scaling::TenorScaled,
    };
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
    let found = triggers(
        |s| adjusted_delta(&now.greeks_at(s), &response).adjusted,
        spot,
        band,
        &TriggerGrid::around(spot),
    );

    // Whether short shares are a practical hedge: the broker's own record
    // of the stock when it has been read, and the request's word besides.
    let hard_to_borrow = request.hard_to_borrow
        || shell
            .trading()
            .asset(strategy.underlying())
            .is_some_and(|asset| !asset.borrowable());
    // What the market prices as the move to the front expiry (M0-12); the
    // lognormal one-sigma only when its quotes are missing.
    let expected = front_expected_move(chain, front, vol, years);

    let state = Lifecycle {
        adjusted_delta: deltas.adjusted,
        band_half_width: band,
        pnl: 0.0,
        profit_target: None,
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

    Ok(HedgeView {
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
    })
}
