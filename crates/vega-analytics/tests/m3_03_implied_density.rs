//! Plan unit M3-03: the L1 market-implied density. Check numbers refer to
//! docs/PLAN.md.
//!
//! Surfaces are M2-07 surfaces of one slice at F1's horizon, 30 days,
//! fitted to spread-free quotes from known eSSVI parameters.

use vega_analytics::distribution::{Lognormal, TerminalDistribution};
use vega_analytics::implied::MarketImplied;
use vega_analytics::market::{ExpiryQuotes, SliceQuotes, VolQuote, VolSurface};
use vega_analytics::payoff::ExpiryPayoff;
use vega_analytics::stats::pop_at_expiry;
use vega_domain::Money;
use vega_quant::essvi::Essvi;
use vega_quant::normal;
use vega_testkit::strategies::{dec_expiry, f1};

const FORWARD: f64 = 100.0;
const YEARS: f64 = 30.0 / 365.0;

/// A surface from `params`, quoted at k from −`reach` to `reach`.
fn surface(params: Essvi, reach: f64) -> VolSurface {
    let n = 24;
    let quotes = (0..=n)
        .map(|i| {
            let k = -reach + 2.0 * reach * f64::from(i) / f64::from(n);
            let vol = params.vol(k, YEARS);
            VolQuote {
                log_moneyness: k,
                bid: vol,
                ask: vol,
                mid: vol,
            }
        })
        .collect();
    VolSurface::build(&[ExpiryQuotes {
        expiry: dec_expiry(),
        quotes: SliceQuotes {
            years: YEARS,
            quotes,
        },
    }])
    .unwrap()
}

fn flat() -> Essvi {
    Essvi {
        theta: 0.20 * 0.20 * YEARS,
        rho: 0.0,
        psi: 0.0,
    }
}

/// Negative skew at F1's ATM variance: within the butterfly bounds
/// ψ²(1 + |ρ|) ≤ 4θ.
fn skewed() -> Essvi {
    Essvi {
        theta: 0.20 * 0.20 * YEARS,
        rho: -0.5,
        psi: 0.06,
    }
}

fn l0() -> Lognormal {
    Lognormal::new(FORWARD, 0.20, YEARS).unwrap()
}

/// ∫ g(x)·pdf(x) dx by Simpson's rule in log price, ±30 ATM log-sds: the
/// skewed wings are heavier than the lognormal's.
fn integrate(d: &impl TerminalDistribution, sd: f64, g: impl Fn(f64) -> f64) -> f64 {
    let half = 30.0 * sd;
    let n = 20_000;
    let h = 2.0 * half / f64::from(n);
    let f = |i: u32| {
        let x = FORWARD * (-half + h * f64::from(i)).exp();
        g(x) * d.pdf(x) * x
    };
    let inner: f64 = (1..n)
        .map(|i| if i % 2 == 1 { 4.0 * f(i) } else { 2.0 * f(i) })
        .sum();
    (f(0) + inner + f(n)) * h / 3.0
}

fn sd() -> f64 {
    0.20 * YEARS.sqrt()
}

// Check 1

#[test]
fn m3_03_a_flat_surface_gives_the_lognormal() {
    let s = surface(flat(), 0.6);
    let l1 = MarketImplied::new(&s, FORWARD, YEARS).unwrap();
    let l0 = l0();
    let mut worst: f64 = 0.0;
    for i in -300..=300 {
        let x = l0.at_z(f64::from(i) / 100.0);
        let relative = (l1.pdf(x) / l0.pdf(x) - 1.0).abs();
        worst = worst.max(relative);
        assert!(relative < 1e-4, "x {x}: {} vs {}", l1.pdf(x), l0.pdf(x));
        assert!((l1.cdf(x) - l0.cdf(x)).abs() < 1e-8);
    }
    eprintln!("m3_03: flat surface density within {worst:.1e} of the lognormal on ±3σ");
}

// Check 2

fn assert_a_distribution(l1: &MarketImplied<'_>, what: &str) {
    let total = integrate(l1, sd(), |_| 1.0);
    let mean = integrate(l1, sd(), |x| x);
    eprintln!("m3_03: {what}: mass {total:.8}, mean {mean:.6}");
    assert!((total - 1.0).abs() <= 1e-4, "{what}: {total}");
    assert!((mean / FORWARD - 1.0).abs() <= 1e-4, "{what}: {mean}");
    assert_eq!(l1.mean(), FORWARD);
    for i in -2_000..=2_000 {
        let x = FORWARD * (f64::from(i) * 0.006 * sd() * 2.0).exp();
        assert!(l1.pdf(x) >= 0.0, "{what}: negative at {x}");
    }
    // The cdf agrees with the density.
    let below = integrate(l1, sd(), |x| if x <= 95.0 { 1.0 } else { 0.0 });
    assert!(
        (below - l1.cdf(95.0)).abs() <= 1e-3,
        "{what}: {below} vs {}",
        l1.cdf(95.0)
    );
    for p in [0.01, 0.25, 0.5, 0.9, 0.999] {
        assert!((l1.cdf(l1.quantile(p)) - p).abs() <= 1e-10, "{what}: p {p}");
    }
}

#[test]
fn m3_03_the_density_is_a_distribution_on_the_forward() {
    let (flat, skewed) = (surface(flat(), 0.6), surface(skewed(), 0.6));
    assert_a_distribution(&MarketImplied::new(&flat, FORWARD, YEARS).unwrap(), "flat");
    assert_a_distribution(
        &MarketImplied::new(&skewed, FORWARD, YEARS).unwrap(),
        "skewed",
    );
}

// Check 3

#[test]
fn m3_03_f1_pop_under_l1_on_a_flat_surface() {
    let s = surface(flat(), 0.6);
    let l1 = MarketImplied::new(&s, FORWARD, YEARS).unwrap();
    let payoff = ExpiryPayoff::new(&f1(), Money::parse("-150").unwrap()).unwrap();
    let pop = pop_at_expiry(&payoff, &l1);
    assert!((pop - 0.743703).abs() <= 1e-4, "{pop}");
    assert!((pop - pop_at_expiry(&payoff, &l0())).abs() <= 1e-9);
}

// Check 4

#[test]
fn m3_03_negative_skew_fattens_the_left_tail() {
    let s = surface(skewed(), 0.6);
    let l1 = MarketImplied::new(&s, FORWARD, YEARS).unwrap();
    // The lognormal at the skewed smile's own ATM vol.
    let atm = (skewed().theta / YEARS).sqrt();
    let lognormal = Lognormal::new(FORWARD, atm, YEARS).unwrap();
    let (skewed_5, flat_5) = (l1.quantile(0.05), lognormal.quantile(0.05));
    eprintln!("m3_03: 5th percentile {skewed_5:.4} with skew, {flat_5:.4} without");
    assert!(skewed_5 < flat_5);
}

// Check 5

/// The density eSSVI `params` imply at `x`, from its closed form.
fn essvi_density(params: Essvi, x: f64) -> f64 {
    let k = (x / FORWARD).ln();
    let w = params.total_variance(k);
    let d = -k / w.sqrt() - 0.5 * w.sqrt();
    normal::pdf(d) * params.density_factor(k) / (x * w.sqrt())
}

#[test]
fn m3_03_mass_beyond_the_quotes_comes_from_the_fitted_wings() {
    // Quotes only within ±0.1 in log-moneyness, about ±1.7 ATM sds.
    let reach = 0.1;
    let s = surface(skewed(), reach);
    let fit = s.fit(dec_expiry()).unwrap().params;
    let l1 = MarketImplied::new(&s, FORWARD, YEARS).unwrap();
    let (low, high) = (FORWARD * (-reach).exp(), FORWARD * reach.exp());
    let wings = l1.cdf(low) + l1.sf(high);
    assert!(wings > 0.05, "{wings}");
    let integrated = integrate(&l1, sd(), |x| if x < low || x > high { 1.0 } else { 0.0 });
    assert!(
        (integrated - wings).abs() <= 1e-3,
        "{integrated} vs {wings}"
    );
    for x in [70.0, 80.0, 88.0, 112.0, 120.0, 130.0] {
        assert!(
            s.at((x / FORWARD).ln(), YEARS).extrapolated,
            "{x} is beyond the quotes"
        );
        let (got, want) = (l1.pdf(x), essvi_density(fit, x));
        assert!((got / want - 1.0).abs() <= 1e-4, "x {x}: {got} vs {want}");
    }
    eprintln!("m3_03: {wings:.4} of the mass lies beyond the quoted strikes");
    assert_a_distribution(&l1, "narrow quotes");
}
