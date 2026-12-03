//! Path weights that move simulated paths' terminal distribution onto a
//! chosen one (docs/DESIGN.md section 7: paths come from L2 or L4 for their
//! dynamics and are weighted to the selected density, after Avellaneda et
//! al., 2001).
//!
//! Path i, ending at x(i), gets the weight r(i) / Σ r with r(i) the target
//! density over the base density at x(i): importance sampling, self-
//! normalised. Path-dependent statistics then take weighted averages over
//! the same paths, so a touch or a managed exit keeps the simulation's
//! dynamics while its terminal odds are the target's.
//!
//! **Effective sample size** is 1 / Σ w², N for equal weights. A target
//! far from the base puts the weight on a few paths, and the weighted
//! statistics are then mostly noise: below a tenth of N the weights are
//! refused as [`WeightError::LowEffectiveSample`].

use crate::distribution::TerminalDistribution;
use crate::path_stats::{Estimate, PathStatsError};

/// The smallest effective sample, as a share of the paths, that is
/// accepted.
pub const MIN_EFFECTIVE_SHARE: f64 = 0.1;

/// Why paths cannot be weighted.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum WeightError {
    #[error("weighting needs at least one path")]
    NoPaths,
    #[error("path {index}'s density ratio is not a finite non-negative number")]
    BadDensity { index: usize },
    #[error("the target puts no weight on any simulated path")]
    NoWeight,
    #[error("the effective sample is {effective:.0} of {paths} paths, below a tenth")]
    LowEffectiveSample { effective: f64, paths: usize },
}

/// Non-negative weights summing to one, one per path in path order.
#[derive(Debug, Clone, PartialEq)]
pub struct PathWeights {
    weights: Vec<f64>,
    effective: f64,
}

impl PathWeights {
    /// Equal weights, 1/N.
    pub fn uniform(paths: usize) -> Result<Self, WeightError> {
        if paths == 0 {
            return Err(WeightError::NoPaths);
        }
        Ok(Self::normalised(vec![1.0; paths]))
    }

    /// Weights that take paths ending at `terminal`, drawn from `base`, to
    /// `target`.
    pub fn match_terminal(
        terminal: &[f64],
        base: &(impl TerminalDistribution + ?Sized),
        target: &(impl TerminalDistribution + ?Sized),
    ) -> Result<Self, WeightError> {
        if terminal.is_empty() {
            return Err(WeightError::NoPaths);
        }
        let ratios = terminal
            .iter()
            .enumerate()
            .map(|(index, &x)| {
                let r = target.pdf(x) / base.pdf(x);
                if r.is_finite() && r >= 0.0 {
                    Ok(r)
                } else {
                    Err(WeightError::BadDensity { index })
                }
            })
            .collect::<Result<Vec<f64>, _>>()?;
        if ratios.iter().all(|r| *r == 0.0) {
            return Err(WeightError::NoWeight);
        }
        let weights = Self::normalised(ratios);
        let paths = weights.weights.len();
        if weights.effective < MIN_EFFECTIVE_SHARE * paths as f64 {
            return Err(WeightError::LowEffectiveSample {
                effective: weights.effective,
                paths,
            });
        }
        Ok(weights)
    }

    fn normalised(ratios: Vec<f64>) -> Self {
        let total: f64 = ratios.iter().sum();
        let weights: Vec<f64> = ratios.iter().map(|r| r / total).collect();
        let effective = 1.0 / weights.iter().map(|w| w * w).sum::<f64>();
        Self { weights, effective }
    }

    pub fn values(&self) -> &[f64] {
        &self.weights
    }

    /// 1 / Σ w².
    pub fn effective_sample_size(&self) -> f64 {
        self.effective
    }

    /// The weighted mean of one value per path.
    pub fn mean(&self, values: &[f64]) -> f64 {
        self.weights.iter().zip(values).map(|(w, v)| w * v).sum()
    }

    /// The weighted mean of one value per path with its self-normalised
    /// importance-sampling error, √(Σ w²·(v − mean)²). With equal weights
    /// that is the sample's standard error but for n in place of n − 1.
    pub fn estimate(&self, values: &[f64]) -> Estimate {
        let mean = self.mean(values);
        let variance: f64 = self
            .weights
            .iter()
            .zip(values)
            .map(|(w, v)| w * w * (v - mean) * (v - mean))
            .sum();
        Estimate {
            value: mean,
            error: variance.sqrt(),
        }
    }

    /// CVaR at `level` of one profit and loss per path: the weighted mean
    /// of the worst outcomes holding 1 − `level` of the weight, the last
    /// of them counted only as far as that weight reaches.
    ///
    /// Its error is `Outcomes::cvar`'s asymptotic one with the effective
    /// sample for n; with equal weights the two agree.
    pub fn cvar(&self, pnl: &[f64], level: f64) -> Result<Estimate, PathStatsError> {
        if !(level > 0.0 && level < 1.0) {
            return Err(PathStatsError::BadLevel);
        }
        if pnl.len() != self.weights.len() || pnl.iter().any(|v| !v.is_finite()) {
            return Err(PathStatsError::BadOutcomes);
        }
        let q = 1.0 - level;
        let mut order: Vec<usize> = (0..pnl.len()).collect();
        order.sort_by(|&a, &b| pnl[a].total_cmp(&pnl[b]));
        // Each tail outcome with the weight it counts for.
        let mut tail: Vec<(f64, f64)> = Vec::new();
        let mut left = q;
        for &i in &order {
            let weight = self.weights[i].min(left);
            if weight > 0.0 {
                tail.push((pnl[i], weight));
            }
            left -= weight;
            // Rounding can leave a sliver of the tail's weight unspent.
            if left <= q * 1e-9 {
                break;
            }
        }
        let held: f64 = tail.iter().map(|(_, w)| w).sum();
        let es = tail.iter().map(|(v, w)| v * w).sum::<f64>() / held;
        let var = tail.last().map_or(es, |(v, _)| *v);
        let spread = tail
            .iter()
            .map(|(v, w)| w * (v - es) * (v - es))
            .sum::<f64>()
            / held;
        Ok(Estimate {
            value: es,
            error: ((spread + level * (es - var) * (es - var)) / (self.effective * q)).sqrt(),
        })
    }

    /// The weighted share of paths where `events` holds, with the self-
    /// normalised importance-sampling error √(Σ w²·(1{event} − p)²).
    pub fn probability(&self, events: &[bool]) -> Estimate {
        let p: f64 = self
            .weights
            .iter()
            .zip(events)
            .filter(|(_, e)| **e)
            .map(|(w, _)| w)
            .sum();
        let variance: f64 = self
            .weights
            .iter()
            .zip(events)
            .map(|(w, &e)| {
                let d = f64::from(u8::from(e)) - p;
                w * w * d * d
            })
            .sum();
        Estimate {
            value: p,
            error: variance.sqrt(),
        }
    }

    /// The weighted `p` quantile of `terminal`: the smallest value at
    /// which the cumulative weight reaches `p`.
    pub fn quantile(&self, terminal: &[f64], p: f64) -> f64 {
        let mut order: Vec<usize> = (0..terminal.len()).collect();
        order.sort_by(|&a, &b| terminal[a].total_cmp(&terminal[b]));
        let mut cumulative = 0.0;
        for &i in &order {
            cumulative += self.weights[i];
            if cumulative >= p {
                return terminal[i];
            }
        }
        terminal[order[order.len() - 1]]
    }

    /// The standard error of [`Self::quantile`] at `p`, for a target with
    /// density `density` there: the error of the weighted cdf at the
    /// quantile over the density.
    pub fn quantile_error(&self, terminal: &[f64], p: f64, density: f64) -> f64 {
        let q = self.quantile(terminal, p);
        let below: Vec<bool> = terminal.iter().map(|x| *x <= q).collect();
        self.probability(&below).error / density
    }
}
