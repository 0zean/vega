//! A sliding-window rate limiter on Tokio's clock.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;

/// Allows at most `limit` grants in any window of the given length.
///
/// A grant waits until the `limit`-th most recent grant is a full window
/// old, so 250 calls at once against 200 per minute run 200 now and 50 a
/// minute later. (A token bucket refilling continuously would let the 50
/// through within the first minute and break the server's own count.)
/// Waiters are served in arrival order, since Tokio's mutex is fair.
#[derive(Debug)]
pub struct RateLimiter {
    limit: usize,
    window: Duration,
    /// The most recent grants, oldest first; never more than `limit`.
    grants: Mutex<VecDeque<Instant>>,
}

impl RateLimiter {
    pub fn new(limit: NonZeroU32, window: Duration) -> Self {
        let limit = limit.get() as usize;
        Self {
            limit,
            window,
            grants: Mutex::new(VecDeque::with_capacity(limit)),
        }
    }

    pub fn per_minute(limit: NonZeroU32) -> Self {
        Self::new(limit, Duration::from_secs(60))
    }

    /// Waits for a grant. Cancel-safe: dropping the future before it
    /// completes leaves the record of past grants untouched.
    pub async fn acquire(&self) {
        let mut grants = self.grants.lock().await;
        if grants.len() == self.limit {
            let oldest = *grants.front().expect("a full window is not empty");
            tokio::time::sleep_until(oldest + self.window).await;
            grants.pop_front();
        }
        grants.push_back(Instant::now());
    }
}
