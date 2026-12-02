//! The six strategy templates with their defaults on a chain (plan unit
//! M9-02): which expiry, which strikes, and where the σ lines that place
//! some of them come from.
//!
//! The rules are `vega_analytics::templates`'. This module supplies what
//! they need from the shell: each chain's market parameters at the default
//! expiry, and the legs as the screen names them.

use vega_analytics::distribution::Lognormal;
use vega_analytics::templates::{DefaultError, DefaultExpiries, Template, TemplateKind};
use vega_app::analysis::MarketParams;
use vega_domain::{ChainSnapshot, Expiry, Instrument, OccSymbol, Strategy};

use crate::dto::{LegView, TemplateLegView, TemplateView};

/// L0's 15.87th and 84.13th percentiles at `expiry`: the lognormal centred
/// on the forward at `market`'s vol, as the analysis draws it. `None` when
/// the expiry has passed or the vol is not one a lognormal can take.
pub fn sigma_lines(
    chain: &ChainSnapshot,
    expiry: Expiry,
    market: MarketParams,
) -> Option<(f64, f64)> {
    let years = expiry.years_from(chain.as_of());
    let forward = chain.spot().as_f64() * ((market.rate - market.carry_yield) * years).exp();
    Lognormal::new(forward, market.vol, years)
        .ok()
        .map(|l0| l0.sigma_lines())
}

/// `kind` with its defaults on `chain`. `market_at` gives the parameters
/// the σ lines are drawn with at the default expiry, or `None` when that
/// expiry has no vol.
pub fn default_template(
    chain: &ChainSnapshot,
    kind: TemplateKind,
    market_at: impl Fn(Expiry) -> Option<MarketParams>,
) -> Result<Template, DefaultError> {
    let expiries = DefaultExpiries::of(chain)?;
    let lines = if kind.needs_sigma_lines() {
        market_at(expiries.front).and_then(|market| sigma_lines(chain, expiries.front, market))
    } else {
        None
    };
    kind.default_on(chain, expiries, lines)
}

/// Every template on `chain`, in the picker's order: its legs, or why it
/// has none.
pub fn views(
    chain: &ChainSnapshot,
    market_at: impl Fn(Expiry) -> Option<MarketParams>,
) -> Vec<TemplateView> {
    TemplateKind::ALL
        .into_iter()
        .map(|kind| {
            let built = default_template(chain, kind, &market_at)
                .map_err(|e| e.to_string())
                .and_then(|template| template.build(chain).map_err(|e| e.to_string()));
            let (legs, reason) = match built {
                Ok(strategy) => (legs_of(&strategy), None),
                Err(reason) => (Vec::new(), Some(reason)),
            };
            TemplateView {
                id: kind.id().to_string(),
                label: kind.label().to_string(),
                legs,
                reason,
            }
        })
        .collect()
}

/// A strategy's option legs by OCC symbol, as the chain drawer adds them.
fn legs_of(strategy: &Strategy) -> Vec<TemplateLegView> {
    strategy
        .legs()
        .iter()
        .zip(LegView::all(strategy))
        .filter_map(|(leg, view)| match &leg.instrument {
            Instrument::Option(c) => Some(TemplateLegView {
                symbol: OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
                    .ok()?
                    .to_string(),
                leg: view,
            }),
            Instrument::Shares(_) => None,
        })
        .collect()
}
