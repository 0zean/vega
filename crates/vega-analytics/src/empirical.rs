//! The distribution of simulated terminal prices: what a model that is
//! only a simulation (L2, L4) answers [`TerminalDistribution`] with.
//!
//! The cdf and quantiles are the sample's own, a step function over the
//! simulated prices; the density is a Gaussian kernel estimate in log
//! return with Silverman's bandwidth; the CRPS is exact for the sample.

use vega_quant::normal;
use vega_quant::paths::Uniforms;

use crate::distribution::TerminalDistribution;

/// The 0-based order statistic for probability `p` of `n` values: the
/// smallest value with at least a share p of the sample at or below it.
pub fn order_index(p: f64, n: usize) -> usize {
    ((p * n as f64).ceil() as usize).clamp(1, n) - 1
}

/// Terminal prices `spot`·e^r for a sample of simulated log returns r.
#[derive(Debug, Clone, PartialEq)]
pub struct Empirical {
    spot: f64,
    /// Terminal log returns, ascending.
    sorted: Vec<f64>,
    mean: f64,
    /// Kernel bandwidth, in log return.
    bandwidth: f64,
}

impl Empirical {
    /// From each path's log return, in any order. `None` with fewer than
    /// two.
    pub fn of_log_returns(spot: f64, log_returns: Vec<f64>) -> Option<Self> {
        if log_returns.len() < 2 {
            return None;
        }
        let mut sorted = log_returns;
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len() as f64;
        let mean = sorted.iter().sum::<f64>() / n;
        let sd = (sorted.iter().map(|r| (r - mean) * (r - mean)).sum::<f64>() / (n - 1.0)).sqrt();
        let iqr = sorted[order_index(0.75, sorted.len())] - sorted[order_index(0.25, sorted.len())];
        // Silverman's rule of thumb.
        let spread = if iqr > 0.0 { sd.min(iqr / 1.34) } else { sd };
        let bandwidth = 0.9 * spread * n.powf(-0.2);
        Some(Self {
            mean: sorted.iter().map(|r| spot * libm::exp(*r)).sum::<f64>() / n,
            spot,
            sorted,
            bandwidth,
        })
    }

    /// The price the log returns are of.
    pub fn spot(&self) -> f64 {
        self.spot
    }

    /// The simulated terminal log returns, ascending.
    pub fn log_returns(&self) -> &[f64] {
        &self.sorted
    }

    /// The kernel bandwidth in log return.
    pub fn bandwidth(&self) -> f64 {
        self.bandwidth
    }

    fn price(&self, log_return: f64) -> f64 {
        self.spot * libm::exp(log_return)
    }

    fn log_return(&self, x: f64) -> f64 {
        (x / self.spot).ln()
    }
}

impl TerminalDistribution for Empirical {
    /// A Gaussian kernel estimate in log price, per $1 of price.
    fn pdf(&self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        let r = self.log_return(x);
        let h = self.bandwidth;
        // Kernels beyond 9 bandwidths add less than 1e-17 each.
        let lo = self.sorted.partition_point(|v| *v < r - 9.0 * h);
        let hi = self.sorted.partition_point(|v| *v <= r + 9.0 * h);
        let sum: f64 = self.sorted[lo..hi]
            .iter()
            .map(|v| normal::pdf((r - v) / h))
            .sum();
        sum / (self.sorted.len() as f64 * h * x)
    }

    /// Where the kernel sum underflows, the nearest path's kernel alone,
    /// in log form: it dominates the sum there, so the log score of an
    /// outcome beyond every path is very negative but finite.
    fn log_pdf(&self, x: f64) -> f64 {
        let density = self.pdf(x);
        if density > 0.0 || x.is_nan() || x <= 0.0 {
            return density.ln();
        }
        let r = self.log_return(x);
        let at = self.sorted.partition_point(|v| *v < r);
        let nearest = [at.checked_sub(1), (at < self.sorted.len()).then_some(at)]
            .into_iter()
            .flatten()
            .map(|i| (r - self.sorted[i]).abs())
            .fold(f64::INFINITY, f64::min);
        let h = self.bandwidth;
        let z = nearest / h;
        -0.5 * z * z - 0.5 * (std::f64::consts::TAU).ln() - (self.sorted.len() as f64 * h * x).ln()
    }

    /// The share of simulated prices at or below `x`.
    fn cdf(&self, x: f64) -> f64 {
        if x.is_nan() || x <= 0.0 {
            return 0.0;
        }
        // On prices, not log returns: ln(x / spot) need not give back the
        // exact log return a quantile came from.
        self.sorted.partition_point(|v| self.price(*v) <= x) as f64 / self.sorted.len() as f64
    }

    /// The simulated price at [`order_index`].
    fn quantile(&self, p: f64) -> f64 {
        self.price(self.sorted[order_index(p, self.sorted.len())])
    }

    fn mean(&self) -> f64 {
        self.mean
    }

    /// Exactly, from the simulated prices: the cdf is a step function, so
    /// quadrature would only approximate it.
    fn crps(&self, y: f64) -> f64 {
        let prices: Vec<f64> = self.sorted.iter().map(|r| self.price(*r)).collect();
        crate::scoring::crps_empirical(&prices, y)
    }

    /// `n` of the simulated prices, drawn with replacement.
    fn sample(&self, seed: u64, n: usize) -> Vec<f64> {
        let mut uniforms = Uniforms::new(seed, 0);
        (0..n)
            .map(|_| self.price(self.sorted[uniforms.next_index(self.sorted.len())]))
            .collect()
    }
}
