use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_MAX_ENTRIES: usize = 16_384;
const DEFAULT_SWEEP_INTERVAL: Duration = Duration::from_secs(5);
const SWEEP_THRESHOLD: usize = 2_048;

#[derive(Debug, Clone)]
struct Bucket {
    count: u32,
    window_started_at: Instant,
}

#[derive(Debug)]
struct LimiterState {
    buckets: HashMap<String, Bucket>,
    last_sweep_at: Instant,
}

#[derive(Debug, Clone)]
pub struct FixedWindowRateLimiter {
    max_requests: u32,
    window: Duration,
    max_entries: usize,
    sweep_interval: Duration,
    state: Arc<Mutex<LimiterState>>,
}

impl FixedWindowRateLimiter {
    pub fn new(max_requests: u32, window: Duration) -> Self {
        Self::with_capacity(max_requests, window, DEFAULT_MAX_ENTRIES)
    }

    pub fn with_capacity(max_requests: u32, window: Duration, max_entries: usize) -> Self {
        Self {
            max_requests,
            window,
            max_entries: max_entries.max(1),
            sweep_interval: DEFAULT_SWEEP_INTERVAL,
            state: Arc::new(Mutex::new(LimiterState {
                buckets: HashMap::new(),
                last_sweep_at: Instant::now(),
            })),
        }
    }

    pub fn check(&self, key: &str) -> Result<(), u64> {
        let now = Instant::now();
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());

        // Time-throttled sweep avoids O(N^2) scans under bursts of distinct keys within one window.
        let should_sweep = guard.buckets.len() >= SWEEP_THRESHOLD
            && now.duration_since(guard.last_sweep_at) >= self.sweep_interval;
        if should_sweep {
            let window = self.window;
            guard
                .buckets
                .retain(|_, bucket| now.duration_since(bucket.window_started_at) < window);
            guard.last_sweep_at = now;
        }

        if let Some(entry) = guard.buckets.get_mut(key) {
            let elapsed = now.duration_since(entry.window_started_at);
            if elapsed >= self.window {
                entry.count = 0;
                entry.window_started_at = now;
            }
            if entry.count >= self.max_requests {
                let remaining = self.window.saturating_sub(elapsed).as_secs().max(1);
                return Err(remaining);
            }
            entry.count += 1;
            return Ok(());
        }

        // Enforce a hard memory bound before inserting a brand-new bucket (fail-closed under flood).
        if guard.buckets.len() >= self.max_entries {
            let window = self.window;
            guard
                .buckets
                .retain(|_, bucket| now.duration_since(bucket.window_started_at) < window);
            guard.last_sweep_at = now;
            if guard.buckets.len() >= self.max_entries {
                return Err(self.window.as_secs().max(1));
            }
        }

        guard.buckets.insert(
            key.to_string(),
            Bucket {
                count: 1,
                window_started_at: now,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::FixedWindowRateLimiter;

    #[test]
    fn enforces_max_requests_and_returns_retry_after() {
        let limiter = FixedWindowRateLimiter::new(2, Duration::from_secs(60));
        assert!(limiter.check("ip:127.0.0.1").is_ok());
        assert!(limiter.check("ip:127.0.0.1").is_ok());

        let err = limiter
            .check("ip:127.0.0.1")
            .expect_err("third request must be rate limited");
        assert!((1..=60).contains(&err));

        // Separate key remains unaffected
        assert!(limiter.check("ip:127.0.0.2").is_ok());
    }

    #[test]
    fn caps_memory_and_fails_closed_for_new_keys_under_flood() {
        let limiter = FixedWindowRateLimiter::with_capacity(5, Duration::from_secs(60), 2);
        assert!(limiter.check("ip:1").is_ok());
        assert!(limiter.check("ip:2").is_ok());

        // Existing tracked key still works within its allowance.
        assert!(limiter.check("ip:1").is_ok());

        // Brand-new key beyond max_entries is rejected without unbounded growth.
        let retry = limiter
            .check("ip:3")
            .expect_err("new key beyond hard cap must be rejected");
        assert_eq!(retry, 60);
    }
}
