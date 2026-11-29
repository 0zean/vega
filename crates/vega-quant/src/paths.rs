//! Simulated price paths that are the same on every run and every thread
//! count.
//!
//! **Streams.** Every path draws its normals from its own generator,
//! seeded from the run's seed and the path's index alone, so which thread
//! simulates a path, and how many threads there are, cannot change it. The
//! generator is xoshiro256++ (Blackman and Vigna), each stream seeded by
//! SplitMix64; normals come from the Box–Muller transform with `libm`'s
//! logarithm, sine and cosine, which give the same bits on every platform.
//!
//! **Antithetic pairs.** With [`PathSpec::antithetic`], paths 2j and 2j + 1
//! share stream j, the second with every draw negated: each pair's draws
//! sum to exactly zero.
//!
//! **Statistics** are summed in path order after simulation, never per
//! thread, so they are bitwise-identical too.

use std::thread;

/// What to simulate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathSpec {
    /// Paths; even when `antithetic`.
    pub paths: usize,
    /// Steps per path, evenly spaced.
    pub steps: usize,
    /// Length of each path in years.
    pub years: f64,
    pub seed: u64,
    pub antithetic: bool,
}

/// Why paths cannot be simulated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("a simulation needs at least one path and one step")]
    Empty,
    #[error("antithetic paths come in pairs, so their number must be even")]
    OddAntithetic,
    #[error("the horizon must be positive and finite")]
    BadHorizon,
    #[error("a simulation needs at least one thread")]
    NoThreads,
}

impl PathSpec {
    fn check(&self) -> Result<(), PathError> {
        if self.paths == 0 || self.steps == 0 {
            return Err(PathError::Empty);
        }
        if self.antithetic && !self.paths.is_multiple_of(2) {
            return Err(PathError::OddAntithetic);
        }
        if !(self.years.is_finite() && self.years > 0.0) {
            return Err(PathError::BadHorizon);
        }
        Ok(())
    }

    /// Years per step.
    pub fn dt(&self) -> f64 {
        self.years / self.steps as f64
    }
}

/// One step of a price process.
pub trait PathModel: Sync {
    /// The value every path starts from.
    fn start(&self) -> f64;
    /// The value one step of `dt` years after `x`, given a standard normal
    /// draw `z`.
    fn step(&self, x: f64, dt: f64, z: f64) -> f64;
}

/// Geometric Brownian motion: dS = μS dt + σS dW, stepped exactly in log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gbm {
    pub spot: f64,
    /// μ, per year.
    pub drift: f64,
    /// σ, per square-root year.
    pub vol: f64,
}

impl PathModel for Gbm {
    fn start(&self) -> f64 {
        self.spot
    }

    fn step(&self, x: f64, dt: f64, z: f64) -> f64 {
        x * libm::exp((self.drift - 0.5 * self.vol * self.vol) * dt + self.vol * dt.sqrt() * z)
    }
}

/// xoshiro256++, seeded by SplitMix64.
#[derive(Debug, Clone)]
struct Xoshiro([u64; 4]);

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Xoshiro {
    fn stream(seed: u64, index: u64) -> Self {
        // Mix the index in before seeding, so neighbouring streams share no
        // state.
        let mut mixer = index;
        let mut state = seed ^ splitmix64(&mut mixer);
        Self(std::array::from_fn(|_| splitmix64(&mut state)))
    }

    fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }

    /// Uniform on (0, 1]: 53 random bits, never zero.
    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) + 1) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}

/// Uniform draws from one stream: the same generator [`Normals`] uses, for
/// models that draw something other than normals (a bootstrap index, say).
#[derive(Debug, Clone)]
pub struct Uniforms(Xoshiro);

impl Uniforms {
    /// Stream `index` of the run seeded `seed`.
    pub fn new(seed: u64, index: u64) -> Self {
        Self(Xoshiro::stream(seed, index))
    }

    /// The generator's next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0.next()
    }

    /// Uniform on (0, 1].
    pub fn next_uniform(&mut self) -> f64 {
        self.0.uniform()
    }

    /// An index in 0..n, as the high word of the next 64 bits times n
    /// (Lemire's mapping without rejection: the bias is below n / 2⁶⁴).
    pub fn next_index(&mut self, n: usize) -> usize {
        ((u128::from(self.0.next()) * n as u128) >> 64) as usize
    }
}

/// Standard normal draws from one stream, by Box–Muller in pairs.
#[derive(Debug, Clone)]
pub struct Normals {
    rng: Xoshiro,
    spare: Option<f64>,
}

impl Normals {
    /// Stream `index` of the run seeded `seed`.
    pub fn new(seed: u64, index: u64) -> Self {
        Self {
            rng: Xoshiro::stream(seed, index),
            spare: None,
        }
    }

    pub fn next_normal(&mut self) -> f64 {
        if let Some(z) = self.spare.take() {
            return z;
        }
        let radius = (-2.0 * libm::log(self.rng.uniform())).sqrt();
        let angle = std::f64::consts::TAU * self.rng.uniform();
        self.spare = Some(radius * libm::sin(angle));
        radius * libm::cos(angle)
    }
}

/// The normal draws path `path` of `spec` uses, one per step.
pub fn draws(spec: &PathSpec, path: usize) -> Vec<f64> {
    let (stream, sign) = if spec.antithetic {
        (path / 2, if path.is_multiple_of(2) { 1.0 } else { -1.0 })
    } else {
        (path, 1.0)
    };
    let mut normals = Normals::new(spec.seed, stream as u64);
    (0..spec.steps)
        .map(|_| sign * normals.next_normal())
        .collect()
}

/// Simulated paths: each holds the start and every step, `steps + 1`
/// values.
#[derive(Debug, Clone, PartialEq)]
pub struct Paths {
    spec: PathSpec,
    values: Vec<f64>,
}

impl Paths {
    pub fn spec(&self) -> &PathSpec {
        &self.spec
    }

    pub fn len(&self) -> usize {
        self.spec.paths
    }

    /// Always false: a simulation has at least one path.
    pub fn is_empty(&self) -> bool {
        self.spec.paths == 0
    }

    /// Path `i`, from its start to its end.
    pub fn path(&self, i: usize) -> &[f64] {
        let width = self.spec.steps + 1;
        &self.values[i * width..(i + 1) * width]
    }

    /// Every path's last value, in path order.
    pub fn terminal(&self) -> impl Iterator<Item = f64> + Clone + '_ {
        let width = self.spec.steps + 1;
        self.values.chunks_exact(width).map(move |p| p[width - 1])
    }
}

/// Runs `model` over `spec`'s paths on `threads` threads.
pub fn simulate(
    model: &impl PathModel,
    spec: &PathSpec,
    threads: usize,
) -> Result<Paths, PathError> {
    let dt = spec.dt();
    simulate_with(spec, threads, |index, path| {
        let z = draws(spec, index);
        let mut x = model.start();
        path[0] = x;
        for (k, value) in path[1..].iter_mut().enumerate() {
            x = model.step(x, dt, z[k]);
            *value = x;
        }
    })
}

/// Runs `fill` over `spec`'s paths on `threads` threads: `fill(i, path)`
/// writes path i's `steps + 1` values. For a model that is not a
/// [`PathModel`]; it stays deterministic as long as path i depends only on
/// i and the seed, by drawing from its own stream.
pub fn simulate_with(
    spec: &PathSpec,
    threads: usize,
    fill: impl Fn(usize, &mut [f64]) + Sync,
) -> Result<Paths, PathError> {
    spec.check()?;
    if threads == 0 {
        return Err(PathError::NoThreads);
    }
    let width = spec.steps + 1;
    let mut values = vec![0.0; spec.paths * width];
    let per_thread = spec.paths.div_ceil(threads);
    let fill = &fill;
    thread::scope(|scope| {
        for (chunk, block) in values.chunks_mut(per_thread * width).enumerate() {
            scope.spawn(move || {
                for (offset, path) in block.chunks_exact_mut(width).enumerate() {
                    fill(chunk * per_thread + offset, path);
                }
            });
        }
    });
    Ok(Paths {
        spec: *spec,
        values,
    })
}

/// Sample moments of some values, summed in order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub mean: f64,
    /// The unbiased sample variance.
    pub variance: f64,
    /// The fourth central moment, for the standard error of the variance.
    pub fourth_moment: f64,
}

impl Summary {
    /// Two passes: the mean, then central moments about it.
    pub fn of(values: impl Iterator<Item = f64> + Clone) -> Self {
        let (count, sum) = values
            .clone()
            .fold((0usize, 0.0), |(n, s), v| (n + 1, s + v));
        let mean = sum / count as f64;
        let (m2, m4) = values.fold((0.0, 0.0), |(m2, m4), v| {
            let d = v - mean;
            let d2 = d * d;
            (m2 + d2, m4 + d2 * d2)
        });
        Self {
            count,
            mean,
            variance: m2 / (count as f64 - 1.0),
            fourth_moment: m4 / count as f64,
        }
    }

    /// Standard error of the mean.
    pub fn mean_error(&self) -> f64 {
        (self.variance / self.count as f64).sqrt()
    }

    /// Standard error of the variance, √((μ₄ − σ⁴) / n).
    pub fn variance_error(&self) -> f64 {
        ((self.fourth_moment - self.variance * self.variance) / self.count as f64).sqrt()
    }
}
