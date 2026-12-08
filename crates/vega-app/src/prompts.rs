//! Lifecycle prompts: what the hedge strip asks you to look at
//! (docs/DESIGN.md section 8.6).
//!
//! A [`Lifecycle`] is what the strip knows about a position at one moment;
//! [`prompts`] maps it to the exact set of conditions that hold:
//!
//! - [`Prompt::HedgeDelta`]: adjusted delta (M5-02) is outside the
//!   no-trade band (M5-03).
//! - [`Prompt::TargetReached`]: P&L (M4-07) is at or above the profit
//!   target.
//! - [`Prompt::StopReached`]: P&L is at or beyond the loss limit.
//! - [`Prompt::ExpiryRisk`]: the front expiry is within
//!   [`EXPIRY_WARNING_DAYS`] days and a short leg expiring then has its
//!   strike within one expected move of spot: gamma and assignment risk.
//! - [`Prompt::AssignmentShortStock`]: as `ExpiryRisk`, for a short call on
//!   a hard-to-borrow name, whose assignment leaves the account short stock
//!   it may not be able to hold.
//! - [`Prompt::VolOutsideBand`]: a surviving leg's implied vol has left the
//!   band drawn around it at entry.
//!
//! A [`Prompter`] remembers what it raised: a condition that persists is
//! raised once, and raised again only after it has cleared and returned.

use std::collections::BTreeSet;

use vega_domain::{Expiry, Right, Timestamp, market_date, new_york_time};

/// The front expiry counts as near from this many days out.
pub const EXPIRY_WARNING_DAYS: i64 = 5;

/// What the strip can ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prompt {
    HedgeDelta,
    TargetReached,
    StopReached,
    ExpiryRisk,
    AssignmentShortStock,
    VolOutsideBand,
}

/// A short option leg, as the expiry rule reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShortLeg {
    pub right: Right,
    pub strike: f64,
    pub expiry: Expiry,
}

/// A surviving leg's implied vol against the band drawn at entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolWatch {
    pub expiry: Expiry,
    /// Implied vol now, and at entry, in vol (1.00 is 100 points).
    pub now: f64,
    pub entry: f64,
    /// Half-width of the entry band, in vol.
    pub band: f64,
}

/// What the strip knows about a position now.
#[derive(Debug, Clone, PartialEq)]
pub struct Lifecycle {
    /// Adjusted delta, in shares.
    pub adjusted_delta: f64,
    /// The no-trade band's half-width, in shares.
    pub band_half_width: f64,
    /// Profit and loss, and the target, in dollars; no target, no prompt.
    pub pnl: f64,
    pub profit_target: Option<f64>,
    /// The loss limit as profit and loss, so negative; no limit, no prompt.
    pub loss_limit: Option<f64>,
    pub spot: f64,
    /// One expected move to the front expiry, in dollars.
    pub expected_move: f64,
    /// Calendar days to the front expiry, and which expiry that is.
    pub front_expiry: Option<(Expiry, i64)>,
    pub shorts: Vec<ShortLeg>,
    pub hard_to_borrow: bool,
    pub vols: Vec<VolWatch>,
}

/// Every prompt `state` calls for.
pub fn prompts(state: &Lifecycle) -> BTreeSet<Prompt> {
    let mut out = BTreeSet::new();
    if state.adjusted_delta.abs() > state.band_half_width {
        out.insert(Prompt::HedgeDelta);
    }
    if state
        .profit_target
        .is_some_and(|target| state.pnl >= target)
    {
        out.insert(Prompt::TargetReached);
    }
    if state.loss_limit.is_some_and(|limit| state.pnl <= limit) {
        out.insert(Prompt::StopReached);
    }
    if let Some((front, days)) = state.front_expiry
        && days <= EXPIRY_WARNING_DAYS
    {
        let near: Vec<&ShortLeg> = state
            .shorts
            .iter()
            .filter(|s| s.expiry == front && (s.strike - state.spot).abs() <= state.expected_move)
            .collect();
        if !near.is_empty() {
            out.insert(Prompt::ExpiryRisk);
            if state.hard_to_borrow && near.iter().any(|s| s.right == Right::Call) {
                out.insert(Prompt::AssignmentShortStock);
            }
        }
    }
    if state.vols.iter().any(|v| (v.now - v.entry).abs() > v.band) {
        out.insert(Prompt::VolOutsideBand);
    }
    out
}

/// Raises each prompt once while its condition holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prompter {
    active: BTreeSet<Prompt>,
}

impl Prompter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The prompts `state` raises that were not already active; anything
    /// that no longer holds is cleared, so it can be raised again later.
    pub fn update(&mut self, state: &Lifecycle) -> BTreeSet<Prompt> {
        let now = prompts(state);
        let raised = now.difference(&self.active).copied().collect();
        self.active = now;
        raised
    }

    /// What holds now.
    pub fn active(&self) -> &BTreeSet<Prompt> {
        &self.active
    }
}

/// What the broker does on the afternoon a contract expires, in the order
/// it happens (docs/DESIGN.md section 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExpiryDayWarning {
    /// 15:00 New York: instructions not to exercise are no longer taken,
    /// so a long leg in the money at the close is exercised.
    ExerciseInstructionsClosed,
    /// 15:15: orders opening a position in the expiring contracts are no
    /// longer taken; they can only be closed.
    OpeningStopped,
    /// 15:30: the broker begins closing expiring positions it judges at
    /// risk, at the market.
    LiquidationStarted,
}

impl ExpiryDayWarning {
    /// Every warning, in the order raised.
    pub const ALL: [Self; 3] = [
        Self::ExerciseInstructionsClosed,
        Self::OpeningStopped,
        Self::LiquidationStarted,
    ];

    /// The time of day in New York, hour and minute, it is raised at.
    pub fn raised_at(self) -> (u32, u32) {
        match self {
            Self::ExerciseInstructionsClosed => (15, 0),
            Self::OpeningStopped => (15, 15),
            Self::LiquidationStarted => (15, 30),
        }
    }
}

/// The warnings that stand at `now` for a position with legs expiring on
/// `expiries`: each from its time of day, on a day one of them expires,
/// for the rest of that day. On any other day, none.
pub fn expiry_day_warnings(
    now: Timestamp,
    expiries: impl IntoIterator<Item = Expiry>,
) -> Vec<ExpiryDayWarning> {
    let today = market_date(now);
    if !expiries.into_iter().any(|expiry| expiry.date() == today) {
        return Vec::new();
    }
    ExpiryDayWarning::ALL
        .into_iter()
        .filter(|warning| {
            let (hour, minute) = warning.raised_at();
            new_york_time(today, hour, minute).is_some_and(|at| now >= at)
        })
        .collect()
}
