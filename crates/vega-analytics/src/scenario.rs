//! The scenario grid: what a position is worth across spot moves and
//! tenor-dependent IV shocks (docs/DESIGN.md section 8.1).
//!
//! Each cell values the position on the horizon date with the underlying
//! moved by a share of today's spot and every surviving leg's implied vol
//! moved by the shock, given at the 30-day tenor and scaled to each leg by
//! `√(30 / days to its expiry)`, so a front month moves more than a back
//! month as it does in a vol spike ([`Horizon::tenor_shocked`]). Vols move
//! from wherever the horizon's dynamics put them, so the grid holds the
//! rest of the model fixed. The zero-move, zero-shock cell is the
//! position's value as it stands.

use crate::multi_expiry::Horizon;
use crate::pricer::Pricer;

/// The moves to value at.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioAxes {
    /// Spot moves as shares of today's spot: −0.20 is 20% lower.
    pub spot_moves: Vec<f64>,
    /// IV shocks at the 30-day tenor, in vol: 0.15 is 15 points.
    pub iv_shocks: Vec<f64>,
}

impl ScenarioAxes {
    /// Spot −20% to +20% in steps of 5%, and IV −15, 0 and +15 points.
    pub fn standard() -> Self {
        Self {
            // i / 20 rather than i × 0.05, so −0.15 is the double nearest
            // −0.15 and not one ulp past it.
            spot_moves: (-4..=4).map(|i| f64::from(i) / 20.0).collect(),
            iv_shocks: vec![-0.15, 0.0, 0.15],
        }
    }
}

/// The position's value in each scenario, in dollars.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioGrid {
    pub axes: ScenarioAxes,
    /// The underlying's price in each column.
    pub spots: Vec<f64>,
    /// `values[i][j]`: the position's value under `iv_shocks[i]` with spot
    /// at `spots[j]`.
    pub values: Vec<Vec<f64>>,
    /// The position's value now: unmoved, unshocked.
    pub current: f64,
}

impl ScenarioGrid {
    /// The change in value from now in cell (`shock`, `move`).
    pub fn change(&self, shock: usize, spot_move: usize) -> f64 {
        self.values[shock][spot_move] - self.current
    }

    /// The cell for a spot move and shock, if both are on the axes exactly.
    pub fn cell(&self, spot_move: f64, shock: f64) -> Option<f64> {
        let j = self.axes.spot_moves.iter().position(|&m| m == spot_move)?;
        let i = self.axes.iv_shocks.iter().position(|&s| s == shock)?;
        Some(self.values[i][j])
    }
}

/// The scenario grid of `horizon` around `spot`, today's price.
pub fn scenario_grid<P: Pricer>(
    horizon: &Horizon<'_, P>,
    spot: f64,
    axes: ScenarioAxes,
) -> ScenarioGrid {
    let spots: Vec<f64> = axes.spot_moves.iter().map(|m| spot * (1.0 + m)).collect();
    let values = axes
        .iv_shocks
        .iter()
        .map(|&shock| {
            let shocked = horizon.tenor_shocked(shock);
            spots.iter().map(|&s| shocked.value_at(s)).collect()
        })
        .collect();
    ScenarioGrid {
        current: horizon.value_at(spot),
        spots,
        values,
        axes,
    }
}
