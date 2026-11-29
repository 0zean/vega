//! eSSVI smiles: one slice per expiry, calibrated in expiry order so the
//! surface is free of butterfly and calendar arbitrage (Corbetta, Cohort,
//! Laachir and Martini, 2019; Hendriks and Martini, 2019).
//!
//! A slice gives total implied variance at log-moneyness k = ln(K / F):
//!
//! w(k) = ½ (θ + ρψk + √((ψk + ρθ)² + θ²(1 − ρ²)))
//!
//! with θ the at-the-money total variance, ρ the skew and ψ = θφ the
//! curvature. ψ = 0 is a flat smile.
//!
//! **Anchoring.** The slice is pinned to the observed total variance θ* at
//! the quote nearest the money, k*: given ρ and ψ, θ is the value with
//! w(k*) = θ*, which is exact in closed form. That leaves two parameters.
//!
//! **Search.** For each ρ, a one-dimensional Brent minimisation over ψ in
//! the interval the no-arbitrage conditions allow; around it, another over
//! ρ. Then, since the anchor is a single noisy quote, a last one over θ
//! with ρ and ψ held, letting w(k*) move anywhere inside that quote's band.
//! Every evaluation of the fit objective counts against
//! [`MAX_EVALUATIONS`].
//!
//! **No arbitrage.** Butterfly (Gatheral and Jacquier, 2014): ψ(1 + |ρ|) < 4
//! and ψ²(1 + |ρ|) ≤ 4θ. Calendar, against the previous accepted slice: θ
//! does not fall, and neither wing slope ψ(1 ± ρ) falls.
//!
//! **Fit.** Each quote's residual is its model vol less its mid vol,
//! divided by its band's half-width (at least [`MIN_HALF_WIDTH`]), so the fit
//! is held hardest where the market is tightest. A slice whose root mean
//! square vol error exceeds the root mean square half-width (at least
//! [`MIN_THRESHOLD`]) is [`FitQuality::Rejected`]: eSSVI cannot follow it,
//! and it is not used as the next slice's calendar floor.

use crate::roots;

/// Objective evaluations allowed per slice.
pub const MAX_EVALUATIONS: u32 = 200;
/// Evaluations for each inner search over ψ.
const INNER_EVALUATIONS: u32 = 14;
/// Evaluations for the final search over θ, the last one counted.
const THETA_EVALUATIONS: u32 = 15;
/// A band narrower than this is treated as this wide.
pub const MIN_HALF_WIDTH: f64 = 1e-4;
/// The rejection threshold is never tighter than this, in vol.
pub const MIN_THRESHOLD: f64 = 1e-3;
/// ρ is searched inside (−1, 1) by this margin.
const RHO_LIMIT: f64 = 0.999;
/// Searches close to this, relative.
const X_TOLERANCE: f64 = 1e-10;

/// The parameters of one slice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Essvi {
    pub theta: f64,
    pub rho: f64,
    pub psi: f64,
}

impl Essvi {
    fn root(&self, k: f64) -> f64 {
        let Self { theta, rho, psi } = *self;
        ((psi * k + rho * theta).powi(2) + theta * theta * (1.0 - rho * rho)).sqrt()
    }

    /// Total implied variance at log-moneyness `k`.
    pub fn total_variance(&self, k: f64) -> f64 {
        0.5 * (self.theta + self.rho * self.psi * k + self.root(k))
    }

    /// Implied vol at `k` for an expiry `years` away.
    pub fn vol(&self, k: f64, years: f64) -> f64 {
        (self.total_variance(k) / years).sqrt()
    }

    /// Gatheral's g(k), proportional to the density the smile implies;
    /// negative where it has butterfly arbitrage.
    pub fn density_factor(&self, k: f64) -> f64 {
        let Self { theta, rho, psi } = *self;
        let r = self.root(k);
        let w = self.total_variance(k);
        let w1 = 0.5 * (rho * psi + psi * (psi * k + rho * theta) / r);
        let w2 = 0.5 * psi * psi * theta * theta * (1.0 - rho * rho) / (r * r * r);
        (1.0 - k * w1 / (2.0 * w)).powi(2) - 0.25 * w1 * w1 * (1.0 / w + 0.25) + 0.5 * w2
    }
}

/// One quote as implied vols, at log-moneyness ln(K / F).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolQuote {
    pub log_moneyness: f64,
    pub bid: f64,
    pub ask: f64,
    pub mid: f64,
}

/// One expiry's quotes.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceQuotes {
    pub years: f64,
    pub quotes: Vec<VolQuote>,
}

/// How well a slice fits its quotes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FitQuality {
    Accepted { rmse: f64 },
    Rejected { rmse: f64, threshold: f64 },
}

impl FitQuality {
    pub fn rmse(&self) -> f64 {
        match *self {
            Self::Accepted { rmse } | Self::Rejected { rmse, .. } => rmse,
        }
    }

    pub fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }
}

/// A calibrated slice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliceFit {
    pub params: Essvi,
    pub quality: FitQuality,
    /// Objective evaluations the fit used.
    pub evaluations: u32,
}

/// Why a slice could not be fitted at all.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EssviError {
    #[error("slice {0} has fewer than three quotes")]
    TooFewQuotes(usize),
    #[error("slice {0} has a quote that is not a positive, finite vol with bid ≤ mid ≤ ask")]
    BadQuote(usize),
    #[error("slice {0} does not expire after the slice before it")]
    Unordered(usize),
    #[error("slice {0} admits no arbitrage-free smile next to the slice before it")]
    NoFeasibleSmile(usize),
}

/// Calibrates every slice, in expiry order. Each accepted slice is the
/// calendar floor of the next.
pub fn calibrate(slices: &[SliceQuotes]) -> Result<Vec<SliceFit>, EssviError> {
    let mut fits = Vec::with_capacity(slices.len());
    let mut floor: Option<Essvi> = None;
    for (s, slice) in slices.iter().enumerate() {
        if s > 0 && slice.years <= slices[s - 1].years {
            return Err(EssviError::Unordered(s));
        }
        let fit = calibrate_slice(s, slice, floor)?;
        if fit.quality.is_accepted() {
            floor = Some(fit.params);
        }
        fits.push(fit);
    }
    Ok(fits)
}

/// The θ that puts w(k*) at θ* for this ρ and ψ.
fn anchored_theta(theta_star: f64, k_star: f64, rho: f64, psi: f64) -> f64 {
    let a = 2.0 * theta_star - rho * psi * k_star;
    (a * a - psi * psi * k_star * k_star) / (4.0 * theta_star)
}

/// The largest ψ in [0, ∞) with a·ψ² + b·ψ + c ≤ 0, for a ≥ 0 and c ≤ 0.
fn largest_root(a: f64, b: f64, c: f64) -> f64 {
    if a <= 0.0 {
        return if b > 0.0 { -c / b } else { f64::INFINITY };
    }
    (-b + (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a)
}

/// The ψ the conditions allow for this ρ, or `None`.
fn psi_range(theta_star: f64, k_star: f64, rho: f64, floor: Option<Essvi>) -> Option<(f64, f64)> {
    let spread = 1.0 + rho.abs();
    let curvature = k_star * k_star * (1.0 - rho * rho) / (4.0 * theta_star);
    // Butterfly: ψ(1 + |ρ|) < 4, and ψ²(1 + |ρ|) ≤ 4θ(ψ), where
    // θ(ψ) = θ* − ρψk* − curvature·ψ².
    let mut high = (4.0 / spread) * (1.0 - 1e-9);
    high = high.min(largest_root(
        spread + 4.0 * curvature,
        4.0 * rho * k_star,
        -4.0 * theta_star,
    ));
    let mut low = 0.0_f64;
    if let Some(p) = floor {
        // Calendar: θ(ψ) ≥ θ_prev, and both wing slopes at least as steep.
        if theta_star < p.theta {
            return None;
        }
        high = high.min(largest_root(
            curvature,
            rho * k_star,
            -(theta_star - p.theta),
        ));
        low = low
            .max(p.psi * (1.0 + p.rho) / (1.0 + rho))
            .max(p.psi * (1.0 - p.rho) / (1.0 - rho));
    }
    (low <= high && high.is_finite()).then_some((low, high))
}

fn calibrate_slice(
    s: usize,
    slice: &SliceQuotes,
    floor: Option<Essvi>,
) -> Result<SliceFit, EssviError> {
    let quotes = &slice.quotes;
    if quotes.len() < 3 {
        return Err(EssviError::TooFewQuotes(s));
    }
    let good = |q: &VolQuote| {
        [q.log_moneyness, q.bid, q.ask, q.mid]
            .iter()
            .all(|x| x.is_finite())
            && q.bid > 0.0
            && q.bid <= q.mid
            && q.mid <= q.ask
    };
    if !(slice.years > 0.0 && quotes.iter().all(good)) {
        return Err(EssviError::BadQuote(s));
    }
    let years = slice.years;
    let anchor = quotes
        .iter()
        .min_by(|a, b| a.log_moneyness.abs().total_cmp(&b.log_moneyness.abs()))
        .expect("three quotes");
    let (k_star, theta_star) = (anchor.log_moneyness, anchor.mid * anchor.mid * years);
    let scales: Vec<f64> = quotes
        .iter()
        .map(|q| (0.5 * (q.ask - q.bid)).max(MIN_HALF_WIDTH))
        .collect();

    let params = |rho: f64, psi: f64| Essvi {
        theta: anchored_theta(theta_star, k_star, rho, psi),
        rho,
        psi,
    };
    let evaluations = std::cell::Cell::new(0_u32);
    let cost = |p: Essvi| -> f64 {
        evaluations.set(evaluations.get() + 1);
        quotes
            .iter()
            .zip(&scales)
            .map(|(q, scale)| {
                let w = p.total_variance(q.log_moneyness);
                if w.is_nan() || w <= 0.0 {
                    return 1e12;
                }
                ((w / years).sqrt() - q.mid).powi(2) / (scale * scale)
            })
            .sum()
    };

    // For each ρ, the best ψ; around that, the best ρ.
    let mut best_psi = std::collections::HashMap::<u64, f64>::new();
    let mut inner = |rho: f64| -> f64 {
        let Some((low, high)) = psi_range(theta_star, k_star, rho, floor) else {
            return f64::INFINITY;
        };
        let (psi, value) = if high - low <= X_TOLERANCE {
            (low, cost(params(rho, low)))
        } else {
            roots::minimize(
                &mut |psi| cost(params(rho, psi)),
                (low, high),
                X_TOLERANCE,
                INNER_EVALUATIONS,
            )
        };
        best_psi.insert(rho.to_bits(), psi);
        value
    };
    let outer_budget = (MAX_EVALUATIONS - THETA_EVALUATIONS) / INNER_EVALUATIONS;
    let (rho, value) = roots::minimize(
        &mut inner,
        (-RHO_LIMIT, RHO_LIMIT),
        X_TOLERANCE,
        outer_budget,
    );
    if !value.is_finite() {
        return Err(EssviError::NoFeasibleSmile(s));
    }
    let psi = best_psi[&rho.to_bits()];
    let anchored = params(rho, psi);

    // The anchor is one noisy quote: let w(k*) move anywhere inside that
    // quote's band, with ρ and ψ held, under the same butterfly and
    // calendar conditions on θ.
    let band_theta = |vol: f64| anchored_theta(vol * vol * years, k_star, rho, psi);
    let low = band_theta(anchor.bid)
        .max(psi * psi * (1.0 + rho.abs()) / 4.0)
        .max(floor.map_or(0.0, |p| p.theta));
    let high = band_theta(anchor.ask);
    let fitted = if low < high && low > 0.0 {
        let budget = THETA_EVALUATIONS.min(MAX_EVALUATIONS.saturating_sub(evaluations.get()));
        let (theta, value) = roots::minimize(
            &mut |theta| cost(Essvi { theta, rho, psi }),
            (low, high),
            X_TOLERANCE,
            budget,
        );
        if value <= cost(anchored) {
            Essvi { theta, rho, psi }
        } else {
            anchored
        }
    } else {
        anchored
    };
    let evaluations = evaluations.get();

    let n = quotes.len() as f64;
    let rmse = (quotes
        .iter()
        .map(|q| (fitted.vol(q.log_moneyness, years) - q.mid).powi(2))
        .sum::<f64>()
        / n)
        .sqrt();
    let threshold = (scales.iter().map(|h| h * h).sum::<f64>() / n)
        .sqrt()
        .max(MIN_THRESHOLD);
    let quality = if rmse <= threshold {
        FitQuality::Accepted { rmse }
    } else {
        FitQuality::Rejected { rmse, threshold }
    };
    Ok(SliceFit {
        params: fitted,
        quality,
        evaluations,
    })
}
