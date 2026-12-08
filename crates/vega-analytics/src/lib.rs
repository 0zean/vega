//! Position-level analysis: risk profile, statistics, hedging, backtest.
//!
//! Pure functions of a strategy and a market snapshot. No I/O.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on.

pub mod adjusted_delta;
pub mod adjustments;
pub mod backtest;
pub mod band;
pub mod baseline;
pub mod buying_power;
pub mod calibrated;
pub mod distribution;
pub mod dynamics;
pub mod empirical;
pub mod etp;
pub mod forward;
pub mod grid;
pub mod hedge_plan;
pub mod historical;
pub mod history;
pub mod implied;
pub mod iv_history;
pub mod journal;
pub mod market;
pub mod multi_expiry;
pub mod p50;
pub mod path_stats;
pub mod payoff;
pub mod pnl;
pub mod policy;
pub mod price_grid;
pub mod pricer;
pub mod profile;
pub mod reconstructed;
pub mod replay;
pub mod scenario;
pub mod scoring;
pub mod stats;
pub mod templates;
pub mod weights;
