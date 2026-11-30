//! The no-trade band and the prices that trigger a hedge (docs/DESIGN.md
//! section 8.3).
//!
//! Hedge only when net adjusted delta leaves a band around zero. Its
//! half-width, in shares, follows Whalley and Wilmott's asymptotic
//! solution for proportional costs:
//!
//! ```text
//! H = ( 3 · k · S · Γ² · e^(−r(T−t)) / (2γ) )^(1/3)
//! ```
//!
//! with `k` the cost of trading the hedge as a share of its value, `S` the
//! underlying's price, `Γ` the position's gamma in shares per $1, `T − t`
//! the time to the position's first expiry and `γ` risk aversion. Higher
//! costs or lower gamma widen the band; it scales with `Γ^(2/3)`, so
//! doubling gamma widens it by `2^(2/3)`, and with no gamma there is
//! nothing to hedge and no band.
//!
//! The strip also shows the band as two spot prices: the nearest price
//! below and above today's at which adjusted delta reaches the band's edge,
//! `+H` or `−H`, holding the band where it is today. Each is searched for
//! across a grid of spots and refined by Brent's method; a side on which
//! adjusted delta stays inside the band across the grid has no trigger.

use vega_quant::roots;

/// The band's inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandInputs {
    /// Proportional cost of trading the hedge: 0.002 is 20 basis points.
    pub cost: f64,
    /// Risk aversion γ: higher is a tighter band.
    pub risk_aversion: f64,
    pub spot: f64,
    /// Position gamma, in shares per $1.
    pub gamma: f64,
    /// Continuously compounded rate.
    pub rate: f64,
    /// Years to the position's first expiry.
    pub years: f64,
}

/// The band's half-width in shares: Whalley and Wilmott's `H`.
pub fn half_width(inputs: &BandInputs) -> f64 {
    let BandInputs {
        cost,
        risk_aversion,
        spot,
        gamma,
        rate,
        years,
    } = *inputs;
    let inside = 3.0 * cost * spot * gamma * gamma * (-rate * years).exp() / (2.0 * risk_aversion);
    inside.cbrt()
}

/// Where to look for triggers: spot from `low` to `high`, `steps` points
/// either side of today's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TriggerGrid {
    pub low: f64,
    pub high: f64,
    pub steps: usize,
}

impl TriggerGrid {
    /// Half to one and a half times today's spot, 200 steps a side.
    pub fn around(spot: f64) -> Self {
        Self {
            low: 0.5 * spot,
            high: 1.5 * spot,
            steps: 200,
        }
    }
}

/// The spot prices at which adjusted delta reaches the band's edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triggers {
    /// The nearest below today's spot, if any inside the grid.
    pub below: Option<f64>,
    /// The nearest above, if any inside the grid.
    pub above: Option<f64>,
}

/// The triggers for a band of `half_width` shares around zero, with
/// `adjusted_delta` giving the position's adjusted delta at a spot.
pub fn triggers(
    mut adjusted_delta: impl FnMut(f64) -> f64,
    spot: f64,
    half_width: f64,
    grid: &TriggerGrid,
) -> Triggers {
    Triggers {
        below: nearest(&mut adjusted_delta, spot, grid.low, half_width, grid.steps),
        above: nearest(&mut adjusted_delta, spot, grid.high, half_width, grid.steps),
    }
}

/// Walking from `spot` toward `end`, the first price at which delta
/// equals `+h` or `−h`.
fn nearest(
    delta: &mut impl FnMut(f64) -> f64,
    spot: f64,
    end: f64,
    h: f64,
    steps: usize,
) -> Option<f64> {
    if steps == 0 || end == spot {
        return None;
    }
    let edges = |d: f64| [d - h, d + h];
    let mut previous = (spot, edges(delta(spot)));
    for i in 1..=steps {
        let s = spot + (end - spot) * i as f64 / steps as f64;
        let here = edges(delta(s));
        // Each edge whose sign changed in this step; the first crossing
        // along the walk is the nearer of them.
        let mut found: Option<f64> = None;
        for ((fa, fb), target) in previous.1.into_iter().zip(here).zip([h, -h]) {
            if fa == 0.0 {
                return Some(previous.0);
            }
            if fa.signum() == fb.signum() && fb != 0.0 {
                continue;
            }
            let root = roots::brent(
                &mut |x| delta(x) - target,
                (previous.0, fa),
                (s, fb),
                1e-12,
                1e-14,
                200,
            )?;
            found = Some(match found {
                Some(other) if (other - spot).abs() < (root - spot).abs() => other,
                _ => root,
            });
        }
        if found.is_some() {
            return found;
        }
        previous = (s, here);
    }
    None
}
