//! Plan unit M3-02: the distribution interface and L0. Check numbers refer
//! to docs/PLAN.md.

use vega_analytics::distribution::{Lognormal, TerminalDistribution, ks_distance};
use vega_testkit::fixtures::anchors;

/// F1's L0: forward 100 (r = q = 0), σ 0.20, 30 days.
fn f1() -> Lognormal {
    Lognormal::new(100.0, 0.20, 30.0 / 365.0).unwrap()
}

/// F1, F3's Dec expiry at σ 1.00 over 21 days, and a wide one: σ 1.00 for
/// a year.
fn cases() -> Vec<Lognormal> {
    vec![
        f1(),
        Lognormal::new(23.463937, 1.00, 21.0 / 365.0).unwrap(),
        Lognormal::new(50.0, 1.00, 1.0).unwrap(),
    ]
}

/// ∫ g(x)·pdf(x) dx by Simpson's rule in log price, ±12 log-sds around the
/// median.
fn integrate(d: &Lognormal, g: impl Fn(f64) -> f64) -> f64 {
    let (centre, half) = (d.median().ln(), 12.0 * d.log_sd());
    let n = 8_000;
    let h = 2.0 * half / n as f64;
    let f = |i: usize| {
        let x = (centre - half + h * i as f64).exp();
        g(x) * d.pdf(x) * x
    };
    let inner: f64 = (1..n)
        .map(|i| if i % 2 == 1 { 4.0 * f(i) } else { 2.0 * f(i) })
        .sum();
    (f(0) + inner + f(n)) * h / 3.0
}

// Check 1

#[test]
fn m3_02_cdf_inverts_the_quantile() {
    for d in cases() {
        let mut worst: f64 = 0.0;
        for i in 1..=999 {
            let p = f64::from(i) / 1000.0;
            let back = d.cdf(d.quantile(p));
            worst = worst.max((back - p).abs());
            assert!((back - p).abs() <= 1e-12, "p {p}: {back}");
        }
        eprintln!("m3_02: cdf(quantile(p)) within {worst:.1e} of p");
    }
}

// Check 2

#[test]
fn m3_02_the_density_integrates_to_one_with_mean_at_the_forward() {
    for d in cases() {
        let total = integrate(&d, |_| 1.0);
        let mean = integrate(&d, |x| x);
        assert!((total - 1.0).abs() <= 1e-8, "{total}");
        assert!(
            (mean - d.forward()).abs() <= 1e-10 * d.forward().max(1.0),
            "{mean} vs {}",
            d.forward()
        );
        assert_eq!(d.mean(), d.forward());
    }
}

// Check 3

#[test]
fn m3_02_f1_quantiles_are_its_sigma_lines() {
    let d = f1();
    let (low, high) = (d.quantile(0.158655), d.quantile(0.841345));
    assert!((low - 94.2724).abs() <= 1e-4, "{low}");
    assert!((high - 105.7275).abs() <= 1e-4, "{high}");
    // The anchors are at exactly Φ(∓1), which the plan's p rounds to six
    // places: those match the generator closely, the rounded p to 1e-4.
    let a = anchors();
    let (exact_low, exact_high) = d.sigma_lines();
    assert!(
        (exact_low - a.number("f1.percentile_15_87")).abs() <= 1e-9,
        "{exact_low}"
    );
    assert!(
        (exact_high - a.number("f1.percentile_84_13")).abs() <= 1e-9,
        "{exact_high}"
    );
    assert!((low - a.number("f1.percentile_15_87")).abs() <= 1e-4);
    assert!((high - a.number("f1.percentile_84_13")).abs() <= 1e-4);
}

// Check 4

#[test]
fn m3_02_seeded_draws_follow_the_cdf() {
    // A seed per case: one seed would give every case the same distance,
    // since each draw is one normal mapped monotonically.
    for (d, seed) in cases().into_iter().zip(20261129..) {
        let draws = d.sample(seed, 100_000);
        assert_eq!(draws.len(), 100_000);
        let distance = ks_distance(&d, &draws);
        eprintln!("m3_02: KS distance {distance:.5} at 100,000 draws");
        assert!(distance < 0.005, "{distance}");
        assert_eq!(
            draws,
            d.sample(seed, 100_000),
            "the same seed, the same draws"
        );
        assert_ne!(draws, d.sample(seed + 100, 100_000));
    }
}
