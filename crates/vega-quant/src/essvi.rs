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
//! and ψ²(1 + |ρ|) ≤ 4θ. Calendar, against the previous accepted slice:
//! [`calendar_free`], which is θ not falling, neither wing slope ψ(1 ± ρ)
//! falling, and one thing more, since those three alone let two slices
//! cross between the money and a wing. A fitted slice is then compared
//! with the one before on a grid ([`crosses`]) and refused if it dips
//! under it.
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

/// Whether `far` lies on or above `near` at every log-moneyness: the
/// condition for no calendar arbitrage between two slices (Hendriks and
/// Martini, 2019). It is exact: a pair that fails it crosses somewhere.
///
/// Three things are necessary: θ does not fall, and neither wing slope
/// ψ(1 ± ρ) falls. They are enough when the curvature per unit of variance,
/// ψ/θ, does not rise. When it does rise, the two slices must also not
/// meet, which is
///
/// (θ₂ − θ₁)(ψ₂²θ₁ − ψ₁²θ₂) ≥ θ₁θ₂(ρ₂ψ₂ − ρ₁ψ₁)²
///
/// Against a flat `near` (ψ₁ = 0) that says the lowest point of `far`,
/// θ₂(1 − ρ₂²), is no lower than θ₁.
pub fn calendar_free(near: &Essvi, far: &Essvi) -> bool {
    far.theta >= near.theta
        && far.psi * (1.0 + far.rho) >= near.psi * (1.0 + near.rho)
        && far.psi * (1.0 - far.rho) >= near.psi * (1.0 - near.rho)
        && apart(near, far)
}

/// The part of [`calendar_free`] beyond the three necessary conditions.
fn apart(near: &Essvi, far: &Essvi) -> bool {
    let (t1, p1, t2, p2) = (near.theta, near.psi, far.theta, far.psi);
    if p2 * t1 <= p1 * t2 {
        return true;
    }
    let skew = p2 * far.rho - p1 * near.rho;
    (t2 - t1) * (p2 * p2 * t1 - p1 * p1 * t2) >= t1 * t2 * skew * skew
}

/// The least θ at which a slice with this ρ and ψ is [`calendar_free`] of
/// `near`, the wing slopes already being steep enough.
fn least_theta(near: &Essvi, rho: f64, psi: f64) -> f64 {
    let (t1, p1) = (near.theta, near.psi);
    if psi <= p1 {
        return t1;
    }
    // The condition is a quadratic in θ, open downward, and this is its
    // lower root; the curvature rule, ψ/θ not rising, starts above it.
    let skew = psi * rho - p1 * near.rho;
    let b = t1 * (psi * psi + p1 * p1 - skew * skew);
    let by_curvature = if p1 > 0.0 {
        psi * t1 / p1
    } else {
        f64::INFINITY
    };
    if b <= 0.0 {
        return by_curvature.max(t1);
    }
    let disc = (b * b - 4.0 * p1 * p1 * t1 * t1 * psi * psi).max(0.0);
    let root = 2.0 * t1 * t1 * psi * psi / (b + disc.sqrt());
    root.min(by_curvature).max(t1)
}

/// The grid [`crosses`] looks on: log-moneyness from −1.5 to 1.5.
pub const GRID_LIMIT: f64 = 1.5;
/// The step of that grid.
pub const GRID_STEP: f64 = 0.01;
/// A dip under the nearer slice smaller than this is rounding.
pub const CROSSING_TOLERANCE: f64 = 1e-12;

/// Where a later slice lies under an earlier one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    /// The log-moneyness of the deepest point found.
    pub log_moneyness: f64,
    /// The later slice's total variance less the earlier one's there:
    /// negative.
    pub gap: f64,
}

/// Looks for `far` under `near` on the grid, and reports the deepest point,
/// refined between its neighbours on the grid. `None` when `far` is nowhere
/// more than [`CROSSING_TOLERANCE`] under `near`.
pub fn crosses(near: &Essvi, far: &Essvi) -> Option<Crossing> {
    let mut gap = |k: f64| far.total_variance(k) - near.total_variance(k);
    let steps = (GRID_LIMIT / GRID_STEP).round() as i32;
    let (k, worst) = (-steps..=steps)
        .map(|i| {
            let k = GRID_STEP * f64::from(i);
            (k, gap(k))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("a grid");
    if worst.is_nan() || worst >= -CROSSING_TOLERANCE {
        return None;
    }
    let (refined, value) = roots::minimize(&mut gap, (k - GRID_STEP, k + GRID_STEP), 1e-9, 60);
    let (log_moneyness, gap) = if value < worst {
        (refined, value)
    } else {
        (k, worst)
    };
    Some(Crossing { log_moneyness, gap })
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

/// Points looked at across a range of ψ for where the calendar condition
/// holds.
const SCAN: u32 = 64;
/// Halvings that close in on each end of that stretch.
const BISECTIONS: u32 = 60;

/// With `ok(inside)` and not `ok(outside)`, a point where `ok` holds, as
/// near as halving gets to where it stops between the two.
fn edge(ok: &impl Fn(f64) -> bool, mut inside: f64, mut outside: f64) -> f64 {
    for _ in 0..BISECTIONS {
        let mid = 0.5 * (inside + outside);
        if mid == inside || mid == outside {
            break;
        }
        if ok(mid) {
            inside = mid;
        } else {
            outside = mid;
        }
    }
    inside
}

/// The longest stretch of [low, high] on which `ok` holds, as far as
/// [`SCAN`] evenly spaced points and `also` show it, with its ends closed
/// in on.
fn admissible(
    (low, high): (f64, f64),
    also: Option<f64>,
    ok: &impl Fn(f64) -> bool,
) -> Option<(f64, f64)> {
    if high - low <= X_TOLERANCE {
        return ok(low).then_some((low, high));
    }
    let mut points: Vec<f64> = (0..=SCAN)
        .map(|i| low + (high - low) * f64::from(i) / f64::from(SCAN))
        .chain(also.filter(|x| low < *x && *x < high))
        .collect();
    points.sort_by(f64::total_cmp);
    // (first, last) of the longest run of points where `ok` holds.
    let mut best: Option<(usize, usize)> = None;
    let mut run: Option<(usize, usize)> = None;
    for (i, &x) in points.iter().enumerate() {
        run = match (ok(x), run) {
            (true, Some((first, _))) => Some((first, i)),
            (true, None) => Some((i, i)),
            (false, _) => None,
        };
        if let Some((first, last)) = run
            && best.is_none_or(|(a, b)| points[last] - points[first] > points[b] - points[a])
        {
            best = Some((first, last));
        }
    }
    let (first, last) = best?;
    let from = if first == 0 {
        low
    } else {
        edge(ok, points[first], points[first - 1])
    };
    let to = if last == points.len() - 1 {
        high
    } else {
        edge(ok, points[last], points[last + 1])
    };
    Some((from, to))
}

/// The stretch of [low, high] from `low` on which `ok` holds, given that it
/// holds on [low, sure]: as far as the first of [`SCAN`] evenly spaced
/// points past `sure` where it does not, closed in on.
fn admissible_from((low, high): (f64, f64), sure: f64, ok: &impl Fn(f64) -> bool) -> (f64, f64) {
    if sure >= high {
        return (low, high);
    }
    let mut last = sure;
    for i in 1..=SCAN {
        let x = sure + (high - sure) * f64::from(i) / f64::from(SCAN);
        if !ok(x) {
            return (low, edge(ok, last, x));
        }
        last = x;
    }
    (low, high)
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
        if !(low <= high && high.is_finite()) {
            return None;
        }
        // Those are the necessary conditions. Inside them, keep to where
        // the two slices stay apart. Where ψ/θ does not rise they do, and
        // that is ψ up to the root of ψ·θ_prev = ψ_prev·θ(ψ).
        let theta = |psi: f64| anchored_theta(theta_star, k_star, rho, psi);
        let ok = |psi: f64| {
            apart(
                &p,
                &Essvi {
                    theta: theta(psi),
                    rho,
                    psi,
                },
            )
        };
        let by_curvature = if p.theta > 0.0 {
            let phi = p.psi / p.theta;
            largest_root(phi * curvature, 1.0 + phi * rho * k_star, -phi * theta_star)
        } else {
            0.0
        };
        return if by_curvature >= low {
            Some(admissible_from((low, high), by_curvature, &ok))
        } else {
            admissible((low, high), None, &ok)
        };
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
    // Beside an earlier slice only some ρ leave any ψ at all, and they can
    // be few: search among those. The earlier slice's own ρ is the likeliest
    // of them.
    let rhos = match floor {
        None => (-RHO_LIMIT, RHO_LIMIT),
        Some(p) => admissible((-RHO_LIMIT, RHO_LIMIT), Some(p.rho), &|rho| {
            psi_range(theta_star, k_star, rho, floor).is_some()
        })
        .ok_or(EssviError::NoFeasibleSmile(s))?,
    };
    let outer_budget = (MAX_EVALUATIONS - THETA_EVALUATIONS) / INNER_EVALUATIONS;
    let (rho, value) = if rhos.1 - rhos.0 <= X_TOLERANCE {
        (rhos.0, inner(rhos.0))
    } else {
        roots::minimize(&mut inner, rhos, X_TOLERANCE, outer_budget)
    };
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
        .max(floor.map_or(0.0, |p| least_theta(&p, rho, psi)));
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
    // The conditions above are exact; this catches what rounding at their
    // edges, or a stretch of ψ the scan misjudged, lets through.
    if floor.is_some_and(|p| crosses(&p, &fitted).is_some()) {
        return Err(EssviError::NoFeasibleSmile(s));
    }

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
