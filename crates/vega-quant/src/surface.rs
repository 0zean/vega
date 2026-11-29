//! The implied vol surface: one smile per expiry, joined in time.
//!
//! **Smiles.** Each expiry's quotes are calibrated with [`essvi::calibrate`].
//! A slice the fit accepts is its eSSVI smile. A slice it rejects (a
//! concave or W-shaped smile ahead of an event, say) falls back to its
//! quotes: total variance at the mids, linear in log-moneyness between
//! them and flat beyond them. Such a slice is [`SliceQuality::Fallback`]; it
//! carries no arbitrage guarantee, and the screen says so.
//!
//! **Time.** At a fixed log-moneyness k = ln(K / F), total variance is
//! linear in time between neighbouring expiries. Before the first expiry
//! the first smile's vol holds (total variance falls to zero with time);
//! past the last, the last smile's vol holds.
//!
//! **Extrapolation.** A point is [`SurfacePoint::extrapolated`] when k lies
//! outside the quoted strikes of an expiry it is read from, or the time is
//! past the last expiry.

use vega_domain::Expiry;

use crate::essvi::{self, Essvi, EssviError, SliceFit, SliceQuotes};

/// One expiry's quotes, as implied vols.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpiryQuotes {
    pub expiry: Expiry,
    pub quotes: SliceQuotes,
}

/// Whether an expiry's smile is the eSSVI fit or its quotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SliceQuality {
    Fitted,
    Fallback,
}

/// The surface at one point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacePoint {
    pub vol: f64,
    pub total_variance: f64,
    pub extrapolated: bool,
}

/// Why no surface was built.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SurfaceError {
    #[error("a surface needs at least one expiry")]
    NoExpiries,
    #[error(transparent)]
    Fit(#[from] EssviError),
}

#[derive(Debug, Clone, PartialEq)]
enum Smile {
    Essvi(Essvi),
    /// (log-moneyness, total variance), ascending in log-moneyness.
    Quotes(Vec<(f64, f64)>),
}

impl Smile {
    fn total_variance(&self, k: f64) -> f64 {
        match self {
            Self::Essvi(params) => params.total_variance(k),
            Self::Quotes(points) => {
                let (first, last) = (points[0], points[points.len() - 1]);
                if k <= first.0 {
                    return first.1;
                }
                if k >= last.0 {
                    return last.1;
                }
                let i = points.partition_point(|&(x, _)| x <= k);
                let ((k1, w1), (k2, w2)) = (points[i - 1], points[i]);
                w1 + (k - k1) / (k2 - k1) * (w2 - w1)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
    expiry: Expiry,
    years: f64,
    fit: SliceFit,
    smile: Smile,
    /// The quoted log-moneyness range.
    quoted: (f64, f64),
}

impl Node {
    fn total_variance(&self, k: f64) -> f64 {
        self.smile.total_variance(k)
    }

    fn outside(&self, k: f64) -> bool {
        k < self.quoted.0 || k > self.quoted.1
    }

    fn point(&self, k: f64) -> SurfacePoint {
        let total_variance = self.total_variance(k);
        SurfacePoint {
            vol: (total_variance / self.years).sqrt(),
            total_variance,
            extrapolated: self.outside(k),
        }
    }
}

/// Smiles at listed expiries, joined in total variance.
#[derive(Debug, Clone, PartialEq)]
pub struct VolSurface {
    nodes: Vec<Node>,
}

impl VolSurface {
    /// Calibrates every expiry, in order, and gates each fit. Expiries must
    /// be given in increasing order of `quotes.years`.
    pub fn build(slices: &[ExpiryQuotes]) -> Result<Self, SurfaceError> {
        if slices.is_empty() {
            return Err(SurfaceError::NoExpiries);
        }
        let quotes: Vec<SliceQuotes> = slices.iter().map(|s| s.quotes.clone()).collect();
        let fits = essvi::calibrate(&quotes)?;
        let nodes = slices
            .iter()
            .zip(fits)
            .map(|(slice, fit)| {
                let years = slice.quotes.years;
                let mut points: Vec<(f64, f64)> = slice
                    .quotes
                    .quotes
                    .iter()
                    .map(|q| (q.log_moneyness, q.mid * q.mid * years))
                    .collect();
                points.sort_by(|a, b| a.0.total_cmp(&b.0));
                let quoted = (points[0].0, points[points.len() - 1].0);
                let smile = if fit.quality.is_accepted() {
                    Smile::Essvi(fit.params)
                } else {
                    Smile::Quotes(points)
                };
                Node {
                    expiry: slice.expiry,
                    years,
                    fit,
                    smile,
                    quoted,
                }
            })
            .collect();
        Ok(Self { nodes })
    }

    /// The expiries, in order.
    pub fn expiries(&self) -> impl Iterator<Item = Expiry> + '_ {
        self.nodes.iter().map(|n| n.expiry)
    }

    fn node(&self, expiry: Expiry) -> Option<&Node> {
        self.nodes.iter().find(|n| n.expiry == expiry)
    }

    /// Whether `expiry`'s smile is its fit or its quotes; `None` for an
    /// expiry the surface does not have.
    pub fn quality(&self, expiry: Expiry) -> Option<SliceQuality> {
        self.node(expiry).map(|n| match n.smile {
            Smile::Essvi(_) => SliceQuality::Fitted,
            Smile::Quotes(_) => SliceQuality::Fallback,
        })
    }

    /// The calibration of `expiry`, accepted or not.
    pub fn fit(&self, expiry: Expiry) -> Option<SliceFit> {
        self.node(expiry).map(|n| n.fit)
    }

    /// The surface at log-moneyness `log_moneyness` and `years` to expiry.
    /// At zero years or fewer the total variance is zero and the vol is the
    /// first smile's.
    pub fn at(&self, log_moneyness: f64, years: f64) -> SurfacePoint {
        let k = log_moneyness;
        let first = &self.nodes[0];
        let last = &self.nodes[self.nodes.len() - 1];
        let flat = |node: &Node, extrapolated: bool| {
            let vol = (node.total_variance(k) / node.years).sqrt();
            SurfacePoint {
                vol,
                total_variance: vol * vol * years.max(0.0),
                extrapolated,
            }
        };
        if years <= first.years {
            if years == first.years {
                return first.point(k);
            }
            return flat(first, first.outside(k));
        }
        if years >= last.years {
            if years == last.years {
                return last.point(k);
            }
            return flat(last, true);
        }
        let after = self.nodes.partition_point(|n| n.years < years);
        let (near, far) = (&self.nodes[after - 1], &self.nodes[after]);
        if years == far.years {
            return far.point(k);
        }
        let weight = (years - near.years) / (far.years - near.years);
        let (w1, w2) = (near.total_variance(k), far.total_variance(k));
        let total_variance = w1 + weight * (w2 - w1);
        SurfacePoint {
            vol: (total_variance / years).sqrt(),
            total_variance,
            extrapolated: near.outside(k) || far.outside(k),
        }
    }
}
