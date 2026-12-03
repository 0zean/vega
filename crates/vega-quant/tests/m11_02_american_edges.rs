//! Plan unit M11-02: the American pricer's closed-form shortcut at its
//! edges, and gamma. Check numbers refer to docs/PLAN.md. Check 4 is
//! M2-02's and M2-03's own tests and `m2_02_budgets.rs`. The reference
//! gammas are `fixtures/quantlib/american_gamma_grid.json`, written by
//! `tools/goldens/quantlib_american_gamma.py`.

use serde_json::Value;
use vega_domain::Right::{self, Call, Put};
use vega_quant::black::{self, Market};
use vega_quant::{american, american_gamma};

fn market(spot: f64, rate: f64, carry_yield: f64) -> Market {
    Market {
        spot,
        rate,
        carry_yield,
    }
}

// Check 1

#[test]
fn m11_02_a_deep_call_under_a_negative_rate_is_worth_its_exercise_value() {
    let m = market(150.0, -0.02, 0.0);
    let european = black::price(Call, &m, 100.0, 0.2, 1.0);
    let american = american::value(Call, &m, 100.0, 0.2, 1.0, 201);
    eprintln!("m11_02: American {american}, European {european}");
    assert!(european < 49.0, "{european}");
    assert!(american >= 50.0, "{american}");
    assert!(american < 50.5, "{american}");
}

#[test]
fn m11_02_the_shortcut_is_taken_only_where_exercise_is_never_early() {
    // (right, rate, carry yield, the closed form applies)
    let table = [
        (Call, 0.04, 0.0, true),
        (Call, 0.0, 0.0, true),
        (Call, 0.04, -0.03, true),
        (Call, -0.02, 0.0, false),
        (Call, -0.05, -0.01, false),
        (Call, 0.04, 0.02, false),
        (Put, 0.0, 0.0, true),
        (Put, -0.02, 0.0, true),
        (Put, -0.02, 0.03, true),
        (Put, 0.0, -0.03, false),
        (Put, -0.01, -0.05, false),
        (Put, 0.04, 0.0, false),
    ];
    for (right, rate, carry_yield, closed) in table {
        // Deep in the money for two years: where exercising early pays, it
        // pays visibly.
        let (spot, strike) = match right {
            Call => (150.0, 100.0),
            Put => (60.0, 100.0),
        };
        let m = market(spot, rate, carry_yield);
        let european = black::price(right, &m, strike, 0.2, 2.0);
        let american = american::value(right, &m, strike, 0.2, 2.0, 201);
        let tag = format!("{right:?} r={rate} q={carry_yield}: {american} vs {european}");
        if closed {
            assert_eq!(american, european, "{tag}");
            assert!(european >= (spot - strike).abs(), "{tag}");
        } else {
            assert!(american > european + 0.05, "{tag}");
        }
    }
}

// Check 2

#[test]
fn m11_02_an_american_value_is_at_least_intrinsic_at_any_rate_and_carry() {
    let mut checked = 0;
    for r in 0..=15 {
        let rate = -0.05 + 0.01 * f64::from(r);
        for q in 0..=12 {
            let carry_yield = -0.10 + 0.05 * f64::from(q);
            let m = market(100.0, rate, carry_yield);
            for right in [Call, Put] {
                for strike in [50.0, 80.0, 100.0, 125.0, 200.0] {
                    for (vol, years) in [(0.05, 2.0), (0.2, 1.0), (0.6, 0.25), (1.5, 7.0 / 365.0)] {
                        let value = american::value(right, &m, strike, vol, years, 201);
                        let intrinsic = match right {
                            Call => (m.spot - strike).max(0.0),
                            Put => (strike - m.spot).max(0.0),
                        };
                        assert!(
                            value >= intrinsic,
                            "{right:?} K={strike} r={rate} q={carry_yield} vol={vol} T={years}: \
                             {value} under {intrinsic}"
                        );
                        assert!(value >= black::price(right, &m, strike, vol, years) - 1e-9);
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 16 * 13 * 2 * 5 * 4);
}

// Check 3

struct Case {
    right: Right,
    market: Market,
    strike: f64,
    vol: f64,
    years: f64,
    gamma: f64,
    /// The largest gamma among the cases of the same market.
    peak: f64,
}

fn gamma_grid() -> Vec<Case> {
    let text = include_str!("../../../fixtures/quantlib/american_gamma_grid.json");
    let document: Value = serde_json::from_str(text).unwrap();
    document["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let f = |key: &str| c[key].as_f64().unwrap();
            Case {
                right: if c["right"] == "call" { Call } else { Put },
                market: market(f("spot"), f("rate"), f("carry_yield")),
                strike: f("strike"),
                vol: f("vol"),
                years: f("days") / 365.0,
                gamma: f("gamma"),
                peak: f("peak"),
            }
        })
        .collect()
}

#[test]
fn m11_02_gamma_matches_the_quantlib_grid_at_201_steps() {
    let grid = gamma_grid();
    assert_eq!(grid.len(), 252);
    let (mut worst, mut at) = (0.0, String::new());
    for c in &grid {
        let got = american::greeks(c.right, &c.market, c.strike, c.vol, c.years, 201).gamma;
        let error = (got - c.gamma).abs() / c.peak;
        if error > worst {
            worst = error;
            at = format!(
                "{:?} S={} K={} r={} q={} vol={} T={:.4}: {got} vs {}",
                c.right,
                c.market.spot,
                c.strike,
                c.market.rate,
                c.market.carry_yield,
                c.vol,
                c.years,
                c.gamma
            );
        }
        assert!(got >= -1e-3 * c.peak, "a negative gamma: {got}");
    }
    eprintln!(
        "m11_02: worst gamma error {:.3}% of its market's peak ({at})",
        100.0 * worst
    );
    assert!(worst < 0.02, "{worst} at {at}");
}

#[test]
fn m11_02_gamma_does_not_swing_as_the_spot_moves() {
    // The textbook put across spots a tenth of a point apart, over the
    // stretch where the exercise boundary lies (near 81.1). Gamma is zero
    // below it, rises to its largest just above it (QuantLib: 0.0379 at
    // 81.2 and 81.4) within one node of the grid, and falls smoothly from
    // there. The second difference of tree values this replaces was out by
    // half the peak on the QuantLib grid.
    let spot = |i: usize| 75.0 + 0.1 * i as f64;
    let gammas: Vec<f64> = (0..=200)
        .map(|i| american::greeks(Put, &market(spot(i), 0.05, 0.0), 100.0, 0.2, 1.0, 201).gamma)
        .collect();
    let peak = gammas.iter().copied().fold(0.0, f64::max);
    assert!((peak - 0.0379).abs() <= 0.02 * 0.0379, "{peak}");
    let first = gammas.iter().position(|g| *g > 0.01 * peak).unwrap();
    let top = gammas.iter().position(|g| *g == peak).unwrap();
    eprintln!(
        "m11_02: gamma rises from spot {:.1} to its peak {peak:.5} at {:.1}",
        spot(first),
        spot(top)
    );
    assert!((80.0..=81.5).contains(&spot(first)), "{}", spot(first));
    assert!(spot(top) - spot(first) <= 1.0, "the rise is one node wide");
    assert!(gammas[..first].iter().all(|g| g.abs() <= 1e-5 * peak));
    // From the peak on it falls, and moves by little at a time: the grid
    // is laid a little differently for each spot, which shows as a wobble
    // of about half a percent of the peak.
    let steps: Vec<f64> = gammas[top..].windows(2).map(|w| w[1] - w[0]).collect();
    let roughest = steps.iter().map(|d| d.abs()).fold(0.0, f64::max);
    eprintln!(
        "m11_02: past the peak gamma moves at most {:.3}% of it per 0.1 of spot",
        100.0 * roughest / peak
    );
    assert!(gammas[200] < 0.75 * peak);
    assert!(roughest < 0.01 * peak, "{roughest} against {peak}");
}

#[test]
fn m11_02_gamma_is_the_closed_form_where_the_value_is() {
    let m = market(23.41, 0.04, 0.0);
    let years = 21.0 / 365.0;
    assert_eq!(
        american::greeks(Call, &m, 25.0, 1.0, years, 201).gamma,
        black::greeks(Call, &m, 25.0, 1.0, years).gamma
    );
    // And the grid, asked the same, agrees with the closed form.
    let grid = american_gamma::gamma(Call, &m, 25.0, 1.0, years, 201);
    let exact = black::greeks(Call, &m, 25.0, 1.0, years).gamma;
    assert!((grid - exact).abs() <= 0.002 * exact, "{grid} vs {exact}");
    // Far from the strike there is none.
    assert_eq!(
        american_gamma::gamma(Put, &market(100.0, 0.05, 0.0), 20.0, 0.1, 0.1, 201),
        0.0
    );
}
