//! Static arbitrage in a set of option quotes: detection, and repair inside
//! each quote's bid-ask band by linear programming (Cohen, Reisinger and
//! Wang, 2020).
//!
//! Quotes are European call prices: a put enters through put-call parity,
//! [`call_equivalent`]. American quotes must first be turned into European
//! ones, which is the vol surface's job. Each expiry is a [`Slice`] with its
//! own forward and discount factor.
//!
//! The conditions, each a linear inequality in the prices:
//! - **Bounds**: D·(F − K)⁺ ≤ C ≤ D·F.
//! - **Vertical**: between neighbouring strikes the call falls, and by no
//!   more than D per unit of strike.
//! - **Butterfly**: the slope between neighbours never decreases (convexity
//!   in strike).
//! - **Calendar**: at the same forward moneyness m = K / F, the normalised
//!   price C / (D·F) never falls as expiry lengthens; equivalently, total
//!   implied variance never falls. The nearer expiry's normalised price at a
//!   far quote's moneyness is bounded from below by extending the chords of
//!   its neighbouring quotes, which convexity guarantees. So a reported
//!   calendar violation is a real one.

use microlp::{ComparisonOp, OptimizationDirection, Problem, SolveOptions};

/// One quote, as a European call price: its band and the price to stay
/// near.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandQuote {
    pub strike: f64,
    pub bid: f64,
    pub ask: f64,
    pub mid: f64,
}

/// The quotes of one expiry, strikes ascending and distinct.
#[derive(Debug, Clone, PartialEq)]
pub struct Slice {
    /// Time to expiry in years; slices are given in increasing order.
    pub years: f64,
    pub forward: f64,
    /// Price today of 1 paid at expiry.
    pub discount: f64,
    pub quotes: Vec<BandQuote>,
}

/// A put price as the call at the same strike, by put-call parity:
/// C = P + D·(F − K). Exact for European options.
pub fn call_equivalent(put: f64, strike: f64, forward: f64, discount: f64) -> f64 {
    put + discount * (forward - strike)
}

/// Which condition a violation breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Bound,
    Vertical,
    Butterfly,
    Calendar,
}

/// A quote a violation involves: its slice and strike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub slice: usize,
    pub strike: f64,
}

/// One broken condition, and by how much, in its own units.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub kind: Kind,
    pub points: Vec<Point>,
    pub amount: f64,
}

/// A condition Σ coeff·price ≥ lower.
#[derive(Debug, Clone)]
struct Row {
    kind: Kind,
    terms: Vec<(usize, usize, f64)>,
    lower: f64,
}

/// A violation smaller than this is rounding.
pub const TOLERANCE: f64 = 1e-10;

/// Chords are extended at most this many times their own width to bound a
/// calendar point; further out the bound says too little to be worth a
/// badly scaled row.
const MAX_EXTENSION: f64 = 10.0;

fn rows(slices: &[Slice]) -> Vec<Row> {
    let mut rows = Vec::new();
    for (s, slice) in slices.iter().enumerate() {
        let (d, f) = (slice.discount, slice.forward);
        let q = &slice.quotes;
        for (i, quote) in q.iter().enumerate() {
            rows.push(Row {
                kind: Kind::Bound,
                terms: vec![(s, i, 1.0)],
                lower: d * (f - quote.strike).max(0.0),
            });
            rows.push(Row {
                kind: Kind::Bound,
                terms: vec![(s, i, -1.0)],
                lower: -d * f,
            });
        }
        for i in 0..q.len().saturating_sub(1) {
            let width = q[i + 1].strike - q[i].strike;
            rows.push(Row {
                kind: Kind::Vertical,
                terms: vec![(s, i, 1.0), (s, i + 1, -1.0)],
                lower: 0.0,
            });
            rows.push(Row {
                kind: Kind::Vertical,
                terms: vec![(s, i, -1.0), (s, i + 1, 1.0)],
                lower: -d * width,
            });
        }
        for i in 1..q.len().saturating_sub(1) {
            let (h1, h2) = (q[i].strike - q[i - 1].strike, q[i + 1].strike - q[i].strike);
            rows.push(Row {
                kind: Kind::Butterfly,
                terms: vec![
                    (s, i - 1, 1.0 / h1),
                    (s, i, -(1.0 / h1 + 1.0 / h2)),
                    (s, i + 1, 1.0 / h2),
                ],
                lower: 0.0,
            });
        }
    }
    for t in 1..slices.len() {
        let (near, far) = (&slices[t - 1], &slices[t]);
        let near_scale = 1.0 / (near.discount * near.forward);
        let far_scale = 1.0 / (far.discount * far.forward);
        let moneyness: Vec<f64> = near
            .quotes
            .iter()
            .map(|q| q.strike / near.forward)
            .collect();
        for (j, quote) in far.quotes.iter().enumerate() {
            let m = quote.strike / far.forward;
            // Near quotes at or below m.
            let below = moneyness.partition_point(|&x| x <= m);
            let chords = [
                (below >= 2).then(|| (below - 2, below - 1)),
                (below + 1 < moneyness.len()).then_some((below, below + 1)),
            ];
            for (a, b) in chords.into_iter().flatten() {
                let (ma, mb) = (moneyness[a], moneyness[b]);
                let w_b = (m - ma) / (mb - ma);
                let w_a = 1.0 - w_b;
                if w_a.abs().max(w_b.abs()) > MAX_EXTENSION {
                    continue;
                }
                rows.push(Row {
                    kind: Kind::Calendar,
                    terms: vec![
                        (t, j, far_scale),
                        (t - 1, a, -w_a * near_scale),
                        (t - 1, b, -w_b * near_scale),
                    ],
                    lower: 0.0,
                });
            }
        }
    }
    rows
}

fn shortfall(row: &Row, prices: &[Vec<f64>]) -> f64 {
    let value: f64 = row.terms.iter().map(|&(s, i, c)| c * prices[s][i]).sum();
    row.lower - value
}

fn violation(row: &Row, slices: &[Slice], amount: f64) -> Violation {
    Violation {
        kind: row.kind,
        points: row
            .terms
            .iter()
            .map(|&(s, i, _)| Point {
                slice: s,
                strike: slices[s].quotes[i].strike,
            })
            .collect(),
        amount,
    }
}

/// Every condition `prices` break by more than `tolerance` ([`TOLERANCE`]
/// is the usual one). `prices` holds one price per quote, slice by slice.
pub fn violations(slices: &[Slice], prices: &[Vec<f64>], tolerance: f64) -> Vec<Violation> {
    rows(slices)
        .iter()
        .filter_map(|row| {
            let amount = shortfall(row, prices);
            (amount > tolerance).then(|| violation(row, slices, amount))
        })
        .collect()
}

/// The quotes' mids, slice by slice.
pub fn mids(slices: &[Slice]) -> Vec<Vec<f64>> {
    slices
        .iter()
        .map(|s| s.quotes.iter().map(|q| q.mid).collect())
        .collect()
}

/// Repaired prices, and the total absolute change from the mids.
#[derive(Debug, Clone, PartialEq)]
pub struct Repaired {
    pub prices: Vec<Vec<f64>>,
    pub adjustment: f64,
}

/// Why no repair was made.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RepairError {
    /// No prices inside the bands meet every condition. `violations` are
    /// the conditions the mids break; `prices` are the mids, untouched.
    #[error("no prices inside the bid-ask bands are free of arbitrage")]
    Infeasible {
        violations: Vec<Violation>,
        prices: Vec<Vec<f64>>,
    },
    #[error("the quotes are not usable: {0}")]
    Invalid(String),
    #[error("the solver failed: {0}")]
    Solver(String),
}

fn check(slices: &[Slice]) -> Result<(), String> {
    for (s, slice) in slices.iter().enumerate() {
        let finite = [slice.years, slice.forward, slice.discount]
            .iter()
            .all(|x| x.is_finite() && *x > 0.0);
        if !finite {
            return Err(format!(
                "slice {s} needs positive years, forward and discount"
            ));
        }
        if s > 0 && slice.years <= slices[s - 1].years {
            return Err(format!("slice {s} does not expire after slice {}", s - 1));
        }
        for (i, q) in slice.quotes.iter().enumerate() {
            let ordered = q.bid <= q.mid && q.mid <= q.ask;
            let usable = [q.strike, q.bid, q.ask, q.mid]
                .iter()
                .all(|x| x.is_finite());
            if !(ordered && usable && q.strike > 0.0) {
                return Err(format!(
                    "slice {s} quote {i} needs bid ≤ mid ≤ ask and a strike"
                ));
            }
            if i > 0 && q.strike <= slice.quotes[i - 1].strike {
                return Err(format!("slice {s} strikes are not ascending at quote {i}"));
            }
        }
    }
    Ok(())
}

/// The prices inside every band, free of arbitrage, nearest the mids in
/// total absolute change. Mids that already break nothing come back as
/// they are.
pub fn repair(slices: &[Slice]) -> Result<Repaired, RepairError> {
    check(slices).map_err(RepairError::Invalid)?;
    let mids = mids(slices);
    let rows = rows(slices);
    if rows.iter().all(|row| shortfall(row, &mids) <= TOLERANCE) {
        return Ok(Repaired {
            prices: mids,
            adjustment: 0.0,
        });
    }

    // price = mid + up − down, with up ≤ ask − mid and down ≤ mid − bid;
    // minimise Σ (up + down).
    let mut problem = Problem::new(OptimizationDirection::Minimize);
    let moves: Vec<Vec<_>> = slices
        .iter()
        .map(|slice| {
            slice
                .quotes
                .iter()
                .map(|q| {
                    (
                        problem.add_var(1.0, (0.0, q.ask - q.mid)),
                        problem.add_var(1.0, (0.0, q.mid - q.bid)),
                    )
                })
                .collect()
        })
        .collect();
    for row in &rows {
        let mut expr = Vec::with_capacity(2 * row.terms.len());
        for &(s, i, c) in &row.terms {
            let (up, down) = moves[s][i];
            expr.push((up, c));
            expr.push((down, -c));
        }
        problem.add_constraint(expr.as_slice(), ComparisonOp::Ge, shortfall(row, &mids));
    }
    let mut options = SolveOptions::default();
    options.tolerances.feasibility = 1e-10;
    let solution = match problem.solve_with(options) {
        Ok(outcome) => outcome
            .into_solution()
            .map_err(|_| RepairError::Solver("interrupted".into()))?,
        Err(microlp::Error::Infeasible) => {
            return Err(RepairError::Infeasible {
                violations: violations(slices, &mids, TOLERANCE),
                prices: mids,
            });
        }
        Err(e) => return Err(RepairError::Solver(e.to_string())),
    };
    let prices: Vec<Vec<f64>> = mids
        .iter()
        .zip(&moves)
        .zip(slices)
        .map(|((row, vars), slice)| {
            row.iter()
                .zip(vars)
                .zip(&slice.quotes)
                .map(|((mid, &(up, down)), q)| {
                    // The solver meets a bound to 1e-10; the band is exact.
                    (mid + solution.var_value(up) - solution.var_value(down)).clamp(q.bid, q.ask)
                })
                .collect()
        })
        .collect();
    let adjustment = mids
        .iter()
        .flatten()
        .zip(prices.iter().flatten())
        .map(|(m, p)| (p - m).abs())
        .sum();
    Ok(Repaired { prices, adjustment })
}
