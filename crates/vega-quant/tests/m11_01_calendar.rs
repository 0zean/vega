//! Plan unit M11-01: the eSSVI calendar condition. Check numbers refer to
//! docs/PLAN.md. M2-06's own checks are `m2_06_essvi.rs`; check 4's
//! `Missing` is `crates/vega-analytics/tests/m11_01_missing.rs`.

use vega_quant::essvi::{
    self, CROSSING_TOLERANCE, Essvi, EssviError, GRID_LIMIT, GRID_STEP, SliceQuotes, VolQuote,
    calendar_free, crosses,
};
use vega_quant::paths::Uniforms;

/// The three conditions the fit held to before this unit: θ not falling
/// and neither wing slope falling.
fn necessary(near: &Essvi, far: &Essvi) -> bool {
    far.theta >= near.theta
        && far.psi * (1.0 + far.rho) >= near.psi * (1.0 + near.rho)
        && far.psi * (1.0 - far.rho) >= near.psi * (1.0 - near.rho)
}

/// The deepest point of `far` under `near` on k from −1.5 to 1.5 in steps
/// of 0.01, as (k, w₂ − w₁).
fn deepest(near: &Essvi, far: &Essvi) -> (f64, f64) {
    (-150..=150)
        .map(|i| {
            let k = 0.01 * f64::from(i);
            (k, far.total_variance(k) - near.total_variance(k))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

/// Quotes at the vols `params` gives, `half_width` either side, on a grid
/// of 0.05 in log-moneyness moved `shift` off the money.
fn quoted(params: Essvi, years: f64, half_width: f64, shift: f64) -> SliceQuotes {
    SliceQuotes {
        years,
        quotes: (-12..=12)
            .map(|i| {
                let k = 0.05 * f64::from(i) + shift;
                let vol = params.vol(k, years);
                VolQuote {
                    log_moneyness: k,
                    bid: vol - half_width,
                    ask: vol + half_width,
                    mid: vol,
                }
            })
            .collect(),
    }
}

// Check 1

const NEAR: Essvi = Essvi {
    theta: 0.040,
    rho: 0.0,
    psi: 0.15,
};
const FAR: Essvi = Essvi {
    theta: 0.041,
    rho: 0.5,
    psi: 0.32,
};

#[test]
fn m11_01_crosses_reports_a_pair_the_old_conditions_let_through() {
    assert!(necessary(&NEAR, &FAR), "it meets the three old conditions");
    assert!(!calendar_free(&NEAR, &FAR));
    let crossing = crosses(&NEAR, &FAR).expect("the pair crosses");
    eprintln!("m11_01: {crossing:?}");
    assert!((crossing.gap - -0.0124).abs() <= 5e-5, "{crossing:?}");
    assert!(
        (crossing.log_moneyness - -0.204).abs() <= 2e-3,
        "{crossing:?}"
    );
    // The point reported is on the slices, not beside them.
    let k = crossing.log_moneyness;
    assert_eq!(crossing.gap, FAR.total_variance(k) - NEAR.total_variance(k));
    // The other way round the later slice is the lower one almost
    // everywhere, and a slice does not cross itself.
    assert!(crosses(&FAR, &NEAR).is_some());
    assert_eq!(crosses(&NEAR, &NEAR), None);
    assert_eq!((GRID_LIMIT, GRID_STEP), (1.5, 0.01));
}

#[test]
fn m11_01_the_condition_and_the_grid_agree_on_seeded_pairs() {
    // Pairs that meet the three old conditions: the new one holds exactly
    // where nothing crosses. The grid here is in each slice's own units
    // and reaches far into both wings.
    let mut rng = Uniforms::new(1101, 0);
    let mut uniform = |low: f64, high: f64| low + (high - low) * rng.next_uniform();
    let (mut free, mut crossing) = (0, 0);
    for _ in 0..20_000 {
        let near = Essvi {
            theta: uniform(0.005, 0.5),
            rho: uniform(-0.99, 0.99),
            psi: uniform(0.001, 2.0),
        };
        let rho = uniform(-0.99, 0.99);
        let steep = (near.psi * (1.0 + near.rho) / (1.0 + rho))
            .max(near.psi * (1.0 - near.rho) / (1.0 - rho));
        let far = Essvi {
            theta: near.theta * (1.0 - 0.3 * uniform(0.0, 1.0).ln()),
            rho,
            psi: steep * (1.0 - 0.5 * uniform(0.0, 1.0).ln()) * (1.0 + 1e-12),
        };
        assert!(necessary(&near, &far));
        let lowest = [near.theta / near.psi, far.theta / far.psi]
            .into_iter()
            .flat_map(|unit| (-600..=600).map(move |i| unit * (f64::from(i) / 100.0).sinh()))
            .map(|k| (far.total_variance(k) - near.total_variance(k)) / near.theta)
            .fold(f64::INFINITY, f64::min);
        if calendar_free(&near, &far) {
            free += 1;
            assert!(lowest >= -1e-12, "{near:?} {far:?}: {lowest}");
        } else {
            crossing += 1;
            assert!(lowest < 0.0, "{near:?} {far:?}: {lowest}");
        }
    }
    eprintln!("m11_01: {free} pairs free of crossing, {crossing} crossing");
    assert!(free >= 5_000 && crossing >= 5_000);
}

// Check 2

#[test]
fn m11_01_no_accepted_pair_crosses_over_2000_seeded_quote_sets() {
    let mut rng = Uniforms::new(1101, 1);
    let mut uniform = |low: f64, high: f64| low + (high - low) * rng.next_uniform();
    let (mut accepted, mut pressed, mut refused) = (0, 0, 0);
    let mut worst = 0.0_f64;
    for set in 0..2_000 {
        // A first slice inside the butterfly conditions, and a second that
        // meets the three old conditions beside it and, more often than
        // not, crosses it: its quotes pull the fit towards a crossing.
        let rho1 = uniform(-0.8, 0.8);
        let theta1 = uniform(0.01, 0.2);
        let cap1 = (4.0 / (1.0 + rho1.abs())).min((4.0 * theta1 / (1.0 + rho1.abs())).sqrt());
        let near = Essvi {
            theta: theta1,
            rho: rho1,
            psi: cap1 * uniform(0.05, 0.6),
        };
        let rho2 = uniform(-0.8, 0.8);
        let theta2 = theta1 * (1.0 + uniform(0.0, 0.5).powi(2));
        let steep = (near.psi * (1.0 + near.rho) / (1.0 + rho2))
            .max(near.psi * (1.0 - near.rho) / (1.0 - rho2));
        let cap2 = (4.0 / (1.0 + rho2.abs())).min((4.0 * theta2 / (1.0 + rho2.abs())).sqrt());
        let far = Essvi {
            theta: theta2,
            rho: rho2,
            psi: (steep * uniform(1.0, 1.6)).min(0.95 * cap2),
        };
        let truth_crosses = deepest(&near, &far).1 < -CROSSING_TOLERANCE;
        let slices = [
            quoted(near, 0.1, uniform(0.001, 0.01), uniform(-0.02, 0.02)),
            quoted(far, 0.3, uniform(0.002, 0.05), uniform(-0.02, 0.02)),
        ];
        let fits = match essvi::calibrate(&slices) {
            Ok(fits) => fits,
            Err(EssviError::NoFeasibleSmile(1)) => {
                refused += 1;
                continue;
            }
            Err(other) => panic!("set {set}: {other}"),
        };
        if !(fits[0].quality.is_accepted() && fits[1].quality.is_accepted()) {
            continue;
        }
        accepted += 1;
        pressed += usize::from(truth_crosses);
        let (k, gap) = deepest(&fits[0].params, &fits[1].params);
        worst = worst.min(gap);
        assert!(
            gap >= -1e-12,
            "set {set}: w₂ − w₁ = {gap} at k = {k}: {:?} under {:?}",
            fits[1].params,
            fits[0].params
        );
    }
    eprintln!(
        "m11_01: {accepted} accepted pairs, {pressed} of them from quotes that cross; \
         {refused} sets with no feasible second smile; deepest w₂ − w₁ {worst:e}"
    );
    assert!(accepted >= 800, "{accepted}");
    assert!(pressed >= 200, "{pressed}");
}

// Check 3

#[test]
fn m11_01_the_m2_06_recovery_fixture_is_inside_the_condition() {
    // The two slices M2-06 check 1 recovers, as `m2_06_essvi.rs` has them.
    let short = Essvi {
        theta: 0.04,
        rho: -0.4,
        psi: 0.15,
    };
    let long = Essvi {
        theta: 0.10,
        rho: -0.35,
        psi: 0.24,
    };
    assert!(calendar_free(&short, &long));
    assert_eq!(crosses(&short, &long), None);
    // And the fit still gives them back, so the condition did not move it.
    let fits =
        essvi::calibrate(&[quoted(short, 0.1, 0.0, 0.0), quoted(long, 0.3, 0.0, 0.0)]).unwrap();
    for (fit, truth) in fits.iter().zip([short, long]) {
        let p = fit.params;
        assert!((p.theta - truth.theta).abs() <= 1e-6, "{p:?}");
        assert!((p.rho - truth.rho).abs() <= 1e-6, "{p:?}");
        assert!((p.psi - truth.psi).abs() <= 1e-6, "{p:?}");
    }
}

// Check 4

#[test]
fn m11_01_a_slice_that_cannot_meet_the_condition_has_no_feasible_smile() {
    // Its total variance at the money is under the earlier slice's: no
    // smile through it lies above that slice.
    let below = Essvi {
        theta: 0.035,
        ..FAR
    };
    let slices = [
        quoted(NEAR, 0.1, 0.002, 0.0),
        quoted(below, 0.3, 0.002, 0.0),
    ];
    assert_eq!(
        essvi::calibrate(&slices),
        Err(EssviError::NoFeasibleSmile(1))
    );
    // The same total variance at the money and another skew: the smiles
    // that do not cross are those with the earlier slice's own ρψ, and the
    // search finds none of them.
    let level = Essvi {
        theta: 0.040,
        ..FAR
    };
    let slices = [quoted(NEAR, 0.1, 0.0, 0.0), quoted(level, 0.3, 0.0, 0.0)];
    assert_eq!(
        essvi::calibrate(&slices),
        Err(EssviError::NoFeasibleSmile(1))
    );
}

#[test]
fn m11_01_quotes_that_cross_are_fitted_without_crossing_or_not_accepted() {
    // Check 1's pair as quotes: the fit of the second is held above the
    // first, so it cannot follow its quotes closely.
    let slices = [quoted(NEAR, 0.1, 0.002, 0.0), quoted(FAR, 0.3, 0.002, 0.0)];
    let fits = essvi::calibrate(&slices).unwrap();
    let (near, far) = (fits[0].params, fits[1].params);
    eprintln!("m11_01: {far:?}, {:?}", fits[1].quality);
    assert_eq!(crosses(&near, &far), None);
    assert!(deepest(&near, &far).1 >= -1e-12);
    assert!(fits[1].quality.rmse() > fits[0].quality.rmse());
}
