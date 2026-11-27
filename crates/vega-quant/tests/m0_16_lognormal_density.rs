//! Plan unit M0-16: the density the chart's distribution layer draws.

use vega_quant::lognormal::Lognormal;

#[test]
fn m0_16_density_is_the_slope_of_the_cdf_and_integrates_to_one() {
    let l0 = Lognormal::new(100.0, 0.20, 30.0 / 365.0).unwrap();
    for level in [80.0, 95.0, 100.0, 104.0, 125.0] {
        let h = 1e-4;
        let slope = (l0.prob_below(level + h) - l0.prob_below(level - h)) / (2.0 * h);
        assert!((l0.density(level) - slope).abs() < 1e-8, "at {level}");
    }
    // Trapezoid rule over a range far wider than the distribution.
    let (from, to, steps) = (40.0, 200.0, 32_000);
    let width = (to - from) / steps as f64;
    let total: f64 = (0..=steps)
        .map(|i| {
            let weight = if i == 0 || i == steps { 0.5 } else { 1.0 };
            weight * l0.density(from + i as f64 * width)
        })
        .sum::<f64>()
        * width;
    assert!((total - 1.0).abs() < 1e-8, "{total}");
    assert_eq!(l0.density(0.0), 0.0);
    assert_eq!(l0.density(-5.0), 0.0);
}
