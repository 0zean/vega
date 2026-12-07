//! The distribution of the underlying's price at a horizon: the seam every
//! probability on screen is computed through (docs/DESIGN.md section 7).
//!
//! [`TerminalDistribution`] is what a model must answer. L0, the lognormal
//! centred on the forward at the ATM vol, is the first implementation and
//! the one other platforms show; later levels (L1 market-implied, L2
//! historical, ...) implement the same trait.

use vega_quant::paths::Normals;

pub use vega_quant::lognormal::{Lognormal, LognormalError};

/// A price's distribution at one future date.
pub trait TerminalDistribution {
    /// Density at `x`, per $1 of price.
    fn pdf(&self, x: f64) -> f64;
    /// The log of the density at `x`. A model whose density can underflow
    /// to zero far out (a kernel estimate) overrides this to stay finite.
    fn log_pdf(&self, x: f64) -> f64 {
        self.pdf(x).ln()
    }
    /// Probability the price ends at or below `x`.
    fn cdf(&self, x: f64) -> f64;
    /// Probability the price ends above `x`. A model whose upper tail can
    /// be computed directly overrides this, so a small tail keeps its
    /// precision.
    fn sf(&self, x: f64) -> f64 {
        1.0 - self.cdf(x)
    }
    /// The price below which the outcome falls with probability `p`, for p
    /// in (0, 1).
    fn quantile(&self, p: f64) -> f64;
    fn mean(&self) -> f64;
    /// `n` independent draws, the same for the same `seed`.
    fn sample(&self, seed: u64, n: usize) -> Vec<f64>;
    /// The continuous ranked probability score of the outcome `y`, ∫ (F(x)
    /// − 1{x ≥ y})² dx: by quadrature of the cdf unless a model knows it
    /// exactly.
    fn crps(&self, y: f64) -> f64 {
        crate::scoring::crps_by_quadrature(self, y)
    }
}

/// A borrowed distribution is the distribution, so one can be wrapped or
/// pooled without being moved.
impl<T: TerminalDistribution + ?Sized> TerminalDistribution for &T {
    fn pdf(&self, x: f64) -> f64 {
        (**self).pdf(x)
    }

    fn log_pdf(&self, x: f64) -> f64 {
        (**self).log_pdf(x)
    }

    fn cdf(&self, x: f64) -> f64 {
        (**self).cdf(x)
    }

    fn sf(&self, x: f64) -> f64 {
        (**self).sf(x)
    }

    fn quantile(&self, p: f64) -> f64 {
        (**self).quantile(p)
    }

    fn mean(&self) -> f64 {
        (**self).mean()
    }

    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        (**self).sample(seed, n)
    }

    fn crps(&self, y: f64) -> f64 {
        (**self).crps(y)
    }
}

/// L0: lognormal, centred on the forward.
impl TerminalDistribution for Lognormal {
    fn pdf(&self, x: f64) -> f64 {
        self.density(x)
    }

    fn cdf(&self, x: f64) -> f64 {
        self.prob_below(x)
    }

    fn sf(&self, x: f64) -> f64 {
        self.prob_above(x)
    }

    fn quantile(&self, p: f64) -> f64 {
        Lognormal::quantile(self, p)
    }

    /// The forward: a risk-neutral price distribution has its mean there.
    fn mean(&self) -> f64 {
        self.forward()
    }

    /// One M3-01 normal stream, `seed`'s stream 0, each draw mapped exactly.
    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        let mut normals = Normals::new(seed, 0);
        (0..n).map(|_| self.at_z(normals.next_normal())).collect()
    }
}

/// The Kolmogorov–Smirnov distance between `draws` and `distribution`: the
/// largest gap between their empirical and true cumulative probabilities.
pub fn ks_distance(distribution: &impl TerminalDistribution, draws: &[f64]) -> f64 {
    let mut sorted = draws.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len() as f64;
    sorted
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let f = distribution.cdf(x);
            (f - i as f64 / n).max((i + 1) as f64 / n - f)
        })
        .fold(0.0, f64::max)
}
