use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Exponential backoff with bounded jitter for retryable upload failures.
/// The policy never retries on its own: callers persist `next_attempt_at`.
#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub base_delay: Duration,
    pub multiplier: f64,
    pub jitter: f64,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            base_delay: Duration::from_secs(2),
            multiplier: 2.0,
            jitter: 0.2,
            max_delay: Duration::from_secs(15 * 60),
        }
    }
}

impl RetryPolicy {
    pub fn deterministic() -> Self {
        Self {
            jitter: 0.0,
            ..Self::default()
        }
    }

    /// Delay before attempt number `attempt` (1-based).
    pub fn delay_for(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        if let Some(retry_after) = retry_after {
            return retry_after;
        }
        let exponent = attempt.saturating_sub(1).min(64);
        let base_ms = self.base_delay.as_millis() as f64;
        let raw_ms = base_ms * self.multiplier.powi(exponent as i32);
        let jittered_ms = raw_ms * (1.0 + self.next_jitter_fraction());
        let capped_ms = jittered_ms.min(self.max_delay.as_millis() as f64);
        Duration::from_millis(capped_ms.round().max(0.0) as u64)
    }

    fn next_jitter_fraction(&self) -> f64 {
        if self.jitter <= 0.0 {
            return 0.0;
        }
        static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
        let counter = COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let mut x = counter ^ nanos.rotate_left(17);
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let unit = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64;
        unit * self.jitter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_exponentially_and_caps() {
        let policy = RetryPolicy::deterministic();
        assert_eq!(policy.delay_for(1, None), Duration::from_secs(2));
        assert_eq!(policy.delay_for(2, None), Duration::from_secs(4));
        assert_eq!(policy.delay_for(3, None), Duration::from_secs(8));
        assert_eq!(policy.delay_for(50, None), Duration::from_secs(15 * 60));
    }

    #[test]
    fn honours_retry_after_exactly() {
        let policy = RetryPolicy::default();
        assert_eq!(
            policy.delay_for(4, Some(Duration::from_secs(7))),
            Duration::from_secs(7)
        );
        assert_eq!(policy.delay_for(4, Some(Duration::ZERO)), Duration::ZERO);
    }

    #[test]
    fn jitter_stays_inside_bound() {
        let policy = RetryPolicy::default();
        for _ in 0..20 {
            let delay = policy.delay_for(1, None);
            assert!(delay >= Duration::from_secs(2));
            assert!(delay <= Duration::from_millis(2400));
        }
    }
}
