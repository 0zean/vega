//! Seeded daily bars and a fixed `History` source, for tests of the price
//! history (plan unit M10-02).

use std::str::FromStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use vega_app::history::{MIN_RETURNS, price_history};
use vega_app::ports::{History, PortError};
use vega_domain::{Bar, Decimal, NaiveDate, Price, Split, Symbol, TimeDelta};

/// Daily variance at 20% a year.
pub const LONG_RUN: f64 = 0.04 / 252.0;

/// `days` weekdays ending on or before `last`, ascending.
pub fn weekdays(last: NaiveDate, days: usize) -> Vec<NaiveDate> {
    // 4 January 2016 was a Monday.
    let monday = NaiveDate::from_ymd_opt(2016, 1, 4).expect("a valid date");
    let mut out = Vec::with_capacity(days);
    let mut day = last;
    while out.len() < days {
        if (day - monday).num_days().rem_euclid(7) < 5 {
            out.push(day);
        }
        day -= TimeDelta::days(1);
    }
    out.reverse();
    out
}

/// `count` daily returns at about 20% a year with variance that clusters:
/// each day's variance moves toward the last day's squared return
/// (M3-13's generator).
pub fn clustered_returns(seed: u64, count: usize) -> Vec<f64> {
    let mut state = seed;
    let mut uniform = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    let mut variance = LONG_RUN;
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let z = (-2.0 * uniform().ln()).sqrt() * (std::f64::consts::TAU * uniform()).cos();
        let r = variance.sqrt() * z;
        variance = 0.1 * LONG_RUN + 0.6 * variance + 0.3 * r * r;
        out.push(r);
    }
    out
}

/// `days` weekday bars of `symbol` ending on `last`, as traded, the last
/// close near `last_close` on today's share basis: before each of
/// `splits`' ex-dates the shares trade at the price the split's factor
/// implies. Prices have four decimals.
///
/// With enough days for L2's filter ([`MIN_RETURNS`] returns, so one more
/// bar than that) the seed is the first, counting up from one fixed here,
/// whose series the filter accepts and whose last month is an ordinary
/// one, within a factor of 1.5 of the long-run variance: a series ending
/// in a storm makes L2 show that accident and not the model's shape. With
/// fewer days no seed could be accepted, and the series is the fixed
/// seed's.
pub fn as_traded(
    symbol: &Symbol,
    last: NaiveDate,
    days: usize,
    last_close: f64,
    splits: &[Split],
) -> Vec<Bar> {
    let build = |seed: u64| -> Vec<Bar> {
        let returns = clustered_returns(seed, days.saturating_sub(1));
        let mut closes = vec![last_close; days];
        for i in (0..days.saturating_sub(1)).rev() {
            closes[i] = closes[i + 1] * (-returns[i]).exp();
        }
        weekdays(last, days)
            .into_iter()
            .zip(closes)
            .map(|(date, close)| {
                let factor: f64 = splits
                    .iter()
                    .filter(|s| s.symbol() == symbol && date < s.ex_date())
                    .map(|s| f64::try_from(s.price_factor()).expect("a finite factor"))
                    .product();
                let close =
                    Decimal::from_str(&format!("{:.4}", close / factor)).expect("a decimal number");
                let close = Price::new(close).expect("a positive price");
                Bar::new(date, close, close, close, close, Decimal::from(1_000_000))
                    .expect("a flat bar is ordered")
            })
            .collect()
    };
    if days <= MIN_RETURNS {
        return build(20261202);
    }
    (20261202..)
        .map(build)
        .find(
            |bars| match price_history(symbol, bars.clone(), splits).value() {
                Some(history) => {
                    let r = &history.returns;
                    let month = r[r.len() - 22..].iter().map(|x| x * x).sum::<f64>() / 22.0;
                    (LONG_RUN / 1.5..=LONG_RUN * 1.5).contains(&month)
                }
                None => false,
            },
        )
        .expect("some seed gives a usable series ending in an ordinary month")
}

/// A history source that answers from fixed bars and splits, notes every
/// call, and can be told to fail its next calls.
#[derive(Debug, Default)]
pub struct FixedHistory {
    pub bars: Vec<Bar>,
    pub splits: Vec<Split>,
    /// Each call as `bars SYMBOL FROM TO` or `splits SYMBOL FROM TO`.
    pub asked: Mutex<Vec<String>>,
    /// Calls still to be failed.
    pub failures: AtomicUsize,
}

impl FixedHistory {
    pub fn new(bars: Vec<Bar>, splits: Vec<Split>) -> Self {
        Self {
            bars,
            splits,
            ..Self::default()
        }
    }

    /// The calls made so far.
    pub fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .expect("no test panics holding it")
            .clone()
    }

    /// Fails the next `calls` calls.
    pub fn fail_next(&self, calls: usize) {
        self.failures.store(calls, Ordering::SeqCst);
    }

    fn note(&self, call: String) -> Result<(), PortError> {
        self.asked
            .lock()
            .expect("no test panics holding it")
            .push(call);
        let failing = self
            .failures
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if failing {
            return Err(PortError::new("the history source is down"));
        }
        Ok(())
    }
}

impl History for FixedHistory {
    async fn daily_bars(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Bar>, PortError> {
        self.note(format!("bars {symbol} {from} {to}"))?;
        Ok(self
            .bars
            .iter()
            .filter(|b| b.date >= from && b.date <= to)
            .copied()
            .collect())
    }

    async fn splits(
        &self,
        symbol: &Symbol,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Split>, PortError> {
        self.note(format!("splits {symbol} {from} {to}"))?;
        Ok(self
            .splits
            .iter()
            .filter(|s| s.symbol() == symbol && s.ex_date() >= from && s.ex_date() <= to)
            .cloned()
            .collect())
    }
}
