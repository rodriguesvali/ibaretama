use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct Bucket {
    count: u32,
    window_started_at: Instant,
}

#[derive(Debug, Clone)]
pub struct FixedWindowRateLimiter {
    max_requests: u32,
    window: Duration,
    buckets: Arc<Mutex<HashMap<String, Bucket>>>,
}

impl FixedWindowRateLimiter {
    pub fn new(max_requests: u32, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn check(&self, key: &str) -> Result<(), u64> {
        let now = Instant::now();
        let mut guard = self.buckets.lock().unwrap_or_else(|e| e.into_inner());

        // Periodically prune stale entries to bound memory growth.
        if guard.len() > 2_048 {
            guard.retain(|_, bucket| now.duration_since(bucket.window_started_at) < self.window);
        }

        let entry = guard.entry(key.to_string()).or_insert(Bucket {
            count: 0,
            window_started_at: now,
        });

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
}
