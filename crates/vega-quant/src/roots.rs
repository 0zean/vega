//! Root finding on a bracket.

/// Brent's method: a root of `f` between `a` and `b`, whose values `fa` and
/// `fb` must straddle zero.
///
/// Stops when |f| is within `f_tolerance`, or the bracket has closed to
/// `x_tolerance` relative to the current estimate. `None` if
/// `max_evaluations` calls of `f` run out first.
pub fn brent(
    f: &mut impl FnMut(f64) -> f64,
    (mut a, mut fa): (f64, f64),
    (mut b, mut fb): (f64, f64),
    f_tolerance: f64,
    x_tolerance: f64,
    max_evaluations: u32,
) -> Option<f64> {
    let mut evaluations = 0;
    if fa.abs() < fb.abs() {
        std::mem::swap(&mut a, &mut b);
        std::mem::swap(&mut fa, &mut fb);
    }
    let (mut c, mut fc) = (a, fa);
    let mut bisected = true;
    let mut d = 0.0;
    while evaluations < max_evaluations {
        if fb.abs() <= f_tolerance || (b - a).abs() <= x_tolerance * b.abs().max(1.0) {
            return Some(b);
        }
        let mut s = if fa != fc && fb != fc {
            // Inverse quadratic interpolation.
            a * fb * fc / ((fa - fb) * (fa - fc))
                + b * fa * fc / ((fb - fa) * (fb - fc))
                + c * fa * fb / ((fc - fa) * (fc - fb))
        } else {
            b - fb * (b - a) / (fb - fa)
        };
        let between = {
            let edge = (3.0 * a + b) / 4.0;
            s > edge.min(b) && s < edge.max(b)
        };
        let slow = if bisected {
            (s - b).abs() >= (b - c).abs() / 2.0
        } else {
            (s - b).abs() >= (c - d).abs() / 2.0
        };
        if !between || slow {
            s = 0.5 * (a + b);
            bisected = true;
        } else {
            bisected = false;
        }
        let fs = f(s);
        evaluations += 1;
        d = c;
        (c, fc) = (b, fb);
        if fa * fs < 0.0 {
            (b, fb) = (s, fs);
        } else {
            (a, fa) = (s, fs);
        }
        if fa.abs() < fb.abs() {
            std::mem::swap(&mut a, &mut b);
            std::mem::swap(&mut fa, &mut fb);
        }
    }
    None
}
