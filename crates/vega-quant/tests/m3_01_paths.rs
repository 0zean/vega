//! Plan unit M3-01: the deterministic path engine. Check numbers refer to
//! docs/PLAN.md.

use vega_quant::paths::{Gbm, PathError, PathSpec, Summary, draws, simulate};

const GBM: Gbm = Gbm {
    spot: 100.0,
    drift: 0.05,
    vol: 0.20,
};

fn spec(paths: usize, seed: u64, antithetic: bool) -> PathSpec {
    PathSpec {
        paths,
        steps: 12,
        years: 1.0,
        seed,
        antithetic,
    }
}

// Check 1

#[test]
fn m3_01_one_seed_gives_the_same_bits_on_one_thread_and_on_eight() {
    for antithetic in [false, true] {
        // An odd split: 1,002 paths over 8 threads leaves a short last chunk.
        let spec = spec(1_002, 20261129, antithetic);
        let one = simulate(&GBM, &spec, 1).unwrap();
        let eight = simulate(&GBM, &spec, 8).unwrap();
        for i in 0..spec.paths {
            let (a, b) = (one.path(i), eight.path(i));
            assert!(
                a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()),
                "path {i} differs"
            );
        }
        let (s1, s8) = (Summary::of(one.terminal()), Summary::of(eight.terminal()));
        assert_eq!(s1.mean.to_bits(), s8.mean.to_bits());
        assert_eq!(s1.variance.to_bits(), s8.variance.to_bits());
        assert_eq!(s1.fourth_moment.to_bits(), s8.fourth_moment.to_bits());
        // And the same again on a second run.
        assert_eq!(simulate(&GBM, &spec, 3).unwrap(), one);
    }
}

// Check 2

#[test]
fn m3_01_two_seeds_give_different_paths() {
    let a = simulate(&GBM, &spec(100, 1, false), 4).unwrap();
    let b = simulate(&GBM, &spec(100, 2, false), 4).unwrap();
    for i in 0..100 {
        assert_ne!(a.path(i)[1..], b.path(i)[1..], "path {i}");
    }
    // Within a run, paths differ from one another too.
    assert_ne!(a.path(0), a.path(1));
}

// Check 3

#[test]
fn m3_01_gbm_terminal_moments_match_the_closed_form() {
    let spec = spec(200_000, 7, false);
    let paths = simulate(&GBM, &spec, 8).unwrap();
    let s = Summary::of(paths.terminal());
    let t = spec.years;
    let mean = GBM.spot * (GBM.drift * t).exp();
    let variance = mean * mean * ((GBM.vol * GBM.vol * t).exp() - 1.0);
    let (z_mean, z_variance) = (
        (s.mean - mean) / s.mean_error(),
        (s.variance - variance) / s.variance_error(),
    );
    eprintln!(
        "m3_01: mean {:.4} vs {mean:.4} ({z_mean:+.2} SE), variance {:.2} vs {variance:.2} ({z_variance:+.2} SE)",
        s.mean, s.variance
    );
    assert!(z_mean.abs() <= 4.0, "{z_mean}");
    assert!(z_variance.abs() <= 4.0, "{z_variance}");
}

// Check 4

#[test]
fn m3_01_antithetic_pairs_of_draws_sum_to_exactly_zero() {
    let spec = spec(2_000, 99, true);
    for j in 0..spec.paths / 2 {
        let (a, b) = (draws(&spec, 2 * j), draws(&spec, 2 * j + 1));
        assert_eq!(a.len(), spec.steps);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x + y, 0.0, "pair {j}");
        }
    }
    // The draws are standard normal: mean near 0, variance near 1.
    let plain = PathSpec {
        antithetic: false,
        ..spec
    };
    let all: Vec<f64> = (0..plain.paths).flat_map(|i| draws(&plain, i)).collect();
    let s = Summary::of(all.iter().copied());
    assert!(s.mean.abs() <= 4.0 * s.mean_error(), "{}", s.mean);
    assert!(
        (s.variance - 1.0).abs() <= 4.0 * s.variance_error(),
        "{}",
        s.variance
    );
}

#[test]
fn m3_01_malformed_specs_are_refused() {
    assert_eq!(simulate(&GBM, &spec(0, 1, false), 1), Err(PathError::Empty));
    assert_eq!(
        simulate(&GBM, &spec(3, 1, true), 1),
        Err(PathError::OddAntithetic)
    );
    assert_eq!(
        simulate(&GBM, &spec(4, 1, false), 0),
        Err(PathError::NoThreads)
    );
    let flat = PathSpec {
        years: 0.0,
        ..spec(4, 1, false)
    };
    assert_eq!(simulate(&GBM, &flat, 1), Err(PathError::BadHorizon));
}
