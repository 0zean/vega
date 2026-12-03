//! Gamma of an American option, from finite differences on a fixed grid.
//!
//! A tree is laid out afresh for every spot, so where the exercise boundary
//! falls between its nodes changes from one spot to the next, and the
//! tree's error with it. A second difference of tree values over a small
//! move in spot is mostly that change. Here one grid in ln(spot / strike)
//! serves every spot at once: the boundary sits where it sits, the error is
//! a smooth function of spot, and the second difference between
//! neighbouring nodes is the gamma.
//!
//! The grid solves the Black-Scholes equation backwards from expiry,
//!
//! ∂V/∂τ = ½σ² ∂²V/∂x² + (r − q − ½σ²) ∂V/∂x − rV,   x = ln(S / K)
//!
//! by Crank–Nicolson steps, the first [`DAMPED`] of them each replaced by
//! two fully implicit half steps so the kink in the payoff does not ring
//! (Rannacher, 1984). Each step's equations are solved together with the
//! condition that the value is never under the exercise value (Brennan and
//! Schwartz, 1977): the grid runs towards the money's deep side, the
//! elimination runs that way too, and the substitution coming back takes
//! the larger of the two at every node.
//!
//! The strike is a node, and so is the spot unless it is within half a
//! node of the strike, where the gamma is read between two nodes. A spot
//! more than [`FAR`] standard deviations from the strike has no gamma to
//! speak of, exercised or worthless, and none is computed.

use vega_domain::Right;

use crate::black::Market;

/// Nodes per standard deviation of the log price over the option's life.
const NODES_PER_DEVIATION: f64 = 20.0;
/// The grid reaches this many standard deviations past the spot and the
/// strike, and as far again as the drift carries the price.
const REACH: f64 = 5.0;
/// Past this many standard deviations between spot and strike, beyond the
/// drift, the gamma is zero.
const FAR: f64 = 12.0;
/// Steps that are taken as two implicit half steps.
const DAMPED: usize = 2;

/// Gamma per share of an American option, in the units of
/// [`crate::black::Greeks::gamma`]. `steps` is the number of time steps;
/// `vol` and `years` must be positive.
pub fn gamma(right: Right, market: &Market, strike: f64, vol: f64, years: f64, steps: u32) -> f64 {
    let Market {
        spot,
        rate,
        carry_yield,
    } = *market;
    let steps = steps.max(4) as usize;
    let deviation = vol * years.sqrt();
    // The grid is in y = ±x, so that the option is in the money at high y
    // for a put as for a call.
    let sign = match right {
        Right::Call => 1.0,
        Right::Put => -1.0,
    };
    let drift = sign * (rate - carry_yield - 0.5 * vol * vol);
    let y0 = sign * (spot / strike).ln();
    if y0.is_nan() || y0.abs() > FAR * deviation + drift.abs() * years {
        return 0.0;
    }

    // The spacing: about `NODES_PER_DEVIATION` to a deviation, and a whole
    // number of nodes from the strike to the spot when they are apart.
    let target = deviation / NODES_PER_DEVIATION;
    let dy = if y0.abs() < 0.5 * target {
        target
    } else {
        y0.abs() / (y0.abs() / target).round().max(1.0)
    };
    let reach = REACH * deviation + drift.abs() * years;
    let below = ((reach - y0.min(0.0)) / dy).ceil() as usize + 1;
    let above = ((reach + y0.max(0.0)) / dy).ceil() as usize + 1;
    let count = below + above + 1;
    let price = |i: usize| strike * (sign * (i as f64 - below as f64) * dy).exp();
    let exercise: Vec<f64> = (0..count)
        .map(|i| (sign * (price(i) - strike)).max(0.0))
        .collect();
    // Far out of the money the option is worth nothing. Far in it, the
    // better of exercising and holding to expiry with no chance left of
    // finishing out.
    let deep = price(count - 1);
    let deepest = |tau: f64| {
        let held = sign * (deep * (-carry_yield * tau).exp() - strike * (-rate * tau).exp());
        held.max(sign * (deep - strike))
    };

    // L V = a·V[i−1] + b·V[i] + c·V[i+1]
    let diffusion = 0.5 * vol * vol / (dy * dy);
    let a = diffusion - 0.5 * drift / dy;
    let b = -2.0 * diffusion - rate;
    let c = diffusion + 0.5 * drift / dy;

    let mut values = exercise.clone();
    let mut rhs = vec![0.0; count];
    let mut scratch = vec![0.0; count];
    let dt = years / steps as f64;
    let mut tau = 0.0;
    // One step of (I − θ·h·L) V' = (I + (1 − θ)·h·L) V, held at or above
    // the exercise value.
    let mut step = |values: &mut Vec<f64>, tau: &mut f64, h: f64, theta: f64| {
        let explicit = (1.0 - theta) * h;
        let implicit = theta * h;
        for i in 1..count - 1 {
            rhs[i] = values[i] + explicit * (a * values[i - 1] + b * values[i] + c * values[i + 1]);
        }
        *tau += h;
        let last = deepest(*tau);
        let (la, lb, lc) = (-implicit * a, 1.0 - implicit * b, -implicit * c);
        // The out-of-the-money end is zero, so the first row has no term
        // from it.
        scratch[1] = lc / lb;
        rhs[1] /= lb;
        for i in 2..count - 1 {
            let pivot = lb - la * scratch[i - 1];
            scratch[i] = lc / pivot;
            rhs[i] = (rhs[i] - la * rhs[i - 1]) / pivot;
        }
        values[0] = 0.0;
        values[count - 1] = last;
        for i in (1..count - 1).rev() {
            let held = rhs[i] - scratch[i] * values[i + 1];
            values[i] = if held > exercise[i] {
                held
            } else {
                exercise[i]
            };
        }
    };
    for n in 0..steps {
        if n < DAMPED {
            step(&mut values, &mut tau, 0.5 * dt, 1.0);
            step(&mut values, &mut tau, 0.5 * dt, 1.0);
        } else {
            step(&mut values, &mut tau, dt, 0.5);
        }
    }

    // Γ = (V_xx − V_x) / S² at a node, and x = ±y.
    let at = |i: usize| {
        let second = (values[i + 1] - 2.0 * values[i] + values[i - 1]) / (dy * dy);
        let first = sign * (values[i + 1] - values[i - 1]) / (2.0 * dy);
        let s = price(i);
        (second - first) / (s * s)
    };
    let position = y0 / dy + below as f64;
    let node = position.round();
    if (position - node).abs() < 1e-9 {
        return at(node as usize);
    }
    let i = position.floor() as usize;
    let weight = position - i as f64;
    (1.0 - weight) * at(i) + weight * at(i + 1)
}
