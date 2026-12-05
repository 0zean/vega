//! Policy simulation: a hedging band replayed over price paths, so the
//! band's width is chosen from evidence (docs/DESIGN.md section 8.5).
//!
//! **Rule.** The position is held to the end of each path. A hedge of
//! shares starts at zero; at each step, including the first, if the
//! position's delta plus the hedge lies outside `±half_width`, shares are
//! traded to bring it back to the nearest edge of the band, Whalley and
//! Wilmott's rule. A half-width of zero rehedges to delta neutral at every
//! step; an infinite one never trades.
//!
//! **Accounting**, per path, in dollars: unhedged P&L is the position's
//! value at the end less its value at the start; the hedge earns its
//! shares times each step's move; each trade costs `k × |shares| × price`.
//! Hedged P&L is unhedged plus the hedge's gain less costs. Financing of
//! the shares is left out. With no trade, hedged P&L is unhedged exactly.
//!
//! **Determinism.** Each path depends only on itself, paths are split
//! across threads in order, and results are summed in path order, so any
//! thread count gives the same bits.

use std::thread;

use vega_quant::paths::{Paths, Summary};

/// A position as the simulation sees it: its value and the delta to hedge
/// at a step of the path, given the underlying's price there.
pub trait Hedged: Sync {
    /// Dollars at step `step` (0 is the start) with the underlying at `spot`.
    fn value(&self, step: usize, spot: f64) -> f64;
    /// Delta to hedge, in shares (M5-02's adjusted delta, typically).
    fn delta(&self, step: usize, spot: f64) -> f64;
}

/// The hedging rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Policy {
    /// Shares either side of delta neutral within which nothing is traded.
    pub half_width: f64,
    /// Proportional cost of trading shares: 0.002 is 20 basis points.
    pub cost: f64,
}

/// One path's outcome.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathOutcome {
    pub unhedged: f64,
    pub hedged: f64,
    /// Dollars paid in trading costs.
    pub cost: f64,
    pub trades: usize,
    /// Shares traded in all, each trade's size counted.
    pub shares_traded: f64,
}

/// One path under `policy`: `path` holds the underlying at every step,
/// start included.
pub fn run(position: &impl Hedged, path: &[f64], policy: &Policy) -> PathOutcome {
    let last = path.len() - 1;
    let unhedged = position.value(last, path[last]) - position.value(0, path[0]);
    let (mut hedge, mut gain, mut cost, mut trades, mut traded) = (0.0, 0.0, 0.0, 0, 0.0);
    for (step, window) in path.windows(2).enumerate() {
        let (spot, next) = (window[0], window[1]);
        let net = position.delta(step, spot) + hedge;
        let target = if net > policy.half_width {
            policy.half_width
        } else if net < -policy.half_width {
            -policy.half_width
        } else {
            net
        };
        if target != net {
            let shares = target - net;
            hedge += shares;
            cost += policy.cost * shares.abs() * spot;
            traded += shares.abs();
            trades += 1;
        }
        gain += hedge * (next - spot);
    }
    PathOutcome {
        unhedged,
        hedged: if trades == 0 {
            unhedged
        } else {
            unhedged + gain - cost
        },
        cost,
        trades,
        shares_traded: traded,
    }
}

/// Every path's outcome, and their summaries.
#[derive(Debug, Clone, PartialEq)]
pub struct PolicyResult {
    pub outcomes: Vec<PathOutcome>,
    pub unhedged: Summary,
    pub hedged: Summary,
    /// Mean trading cost per path.
    pub mean_cost: f64,
    /// Trades over all paths.
    pub trades: usize,
}

/// `policy` over every path of `paths`, on `threads` threads (at least
/// one).
pub fn simulate(
    position: &impl Hedged,
    paths: &Paths,
    policy: &Policy,
    threads: usize,
) -> PolicyResult {
    let n = paths.len();
    let mut outcomes = vec![
        PathOutcome {
            unhedged: 0.0,
            hedged: 0.0,
            cost: 0.0,
            trades: 0,
            shares_traded: 0.0,
        };
        n
    ];
    let per_thread = n.div_ceil(threads.max(1));
    thread::scope(|scope| {
        for (chunk, block) in outcomes.chunks_mut(per_thread).enumerate() {
            scope.spawn(move || {
                for (offset, out) in block.iter_mut().enumerate() {
                    *out = run(position, paths.path(chunk * per_thread + offset), policy);
                }
            });
        }
    });
    let unhedged = Summary::of(outcomes.iter().map(|o| o.unhedged));
    let hedged = Summary::of(outcomes.iter().map(|o| o.hedged));
    let mean_cost = outcomes.iter().map(|o| o.cost).sum::<f64>() / n as f64;
    let trades = outcomes.iter().map(|o| o.trades).sum();
    PolicyResult {
        outcomes,
        unhedged,
        hedged,
        mean_cost,
        trades,
    }
}

/// A position tabulated ahead of a simulation: its value and delta at
/// evenly spaced prices at every step, read linearly between them and held
/// at the end values beyond them. Pricing a position at every step of every
/// path is thousands of valuations a path; this is `points` a step.
#[derive(Debug, Clone, PartialEq)]
pub struct Tabulated {
    low: f64,
    spacing: f64,
    points: usize,
    /// `points` values for each step, then the same of deltas.
    values: Vec<f64>,
    deltas: Vec<f64>,
}

impl Tabulated {
    /// Tabulates `at(step, spot)`, which gives (value, delta), for steps 0
    /// to `steps` at `points` prices from `low` to `high`. `at` returning
    /// `None` stops the work, and so does this.
    pub fn build(
        steps: usize,
        (low, high): (f64, f64),
        points: usize,
        mut at: impl FnMut(usize, f64) -> Option<(f64, f64)>,
    ) -> Option<Self> {
        let points = points.max(2);
        let spacing = (high - low) / (points - 1) as f64;
        let mut values = Vec::with_capacity((steps + 1) * points);
        let mut deltas = Vec::with_capacity((steps + 1) * points);
        for step in 0..=steps {
            for i in 0..points {
                let (value, delta) = at(step, low + spacing * i as f64)?;
                values.push(value);
                deltas.push(delta);
            }
        }
        Some(Self {
            low,
            spacing,
            points,
            values,
            deltas,
        })
    }

    fn read(&self, table: &[f64], step: usize, spot: f64) -> f64 {
        let row = &table[step * self.points..(step + 1) * self.points];
        let x = ((spot - self.low) / self.spacing).clamp(0.0, (self.points - 1) as f64);
        let i = (x.floor() as usize).min(self.points - 2);
        row[i] + (x - i as f64) * (row[i + 1] - row[i])
    }
}

impl Hedged for Tabulated {
    fn value(&self, step: usize, spot: f64) -> f64 {
        self.read(&self.values, step, spot)
    }

    fn delta(&self, step: usize, spot: f64) -> f64 {
        self.read(&self.deltas, step, spot)
    }
}
