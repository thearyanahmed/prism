//! shared state for request logging and profile-driven behavior

use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::profile::Profile;

/// logged request entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestLog {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    pub headers: HashMap<String, String>,
    pub body: Option<String>,
    pub response_status: u16,
    pub response_time_ms: u64,
}

/// rate limit window state
struct RateLimitState {
    request_count: u64,
    window_start: Instant,
}

impl RateLimitState {
    fn new() -> Self {
        Self {
            request_count: 0,
            window_start: Instant::now(),
        }
    }

    fn reset(&mut self) {
        self.request_count = 0;
        self.window_start = Instant::now();
    }
}

/// circuit breaker state
struct CircuitBreakerState {
    failure_count: u64,
    outage_start: Option<Instant>,
}

impl CircuitBreakerState {
    fn new() -> Self {
        Self {
            failure_count: 0,
            outage_start: None,
        }
    }

    fn reset(&mut self) {
        self.failure_count = 0;
        self.outage_start = None;
    }
}

/// shared application state
pub struct AppState {
    pub profile: Profile,
    logs: RwLock<Vec<RequestLog>>,
    log_counter: AtomicU64,
    rate_limit: RwLock<RateLimitState>,
    circuit_breaker: RwLock<CircuitBreakerState>,
    start_time: Instant,
}

impl AppState {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            logs: RwLock::new(Vec::new()),
            log_counter: AtomicU64::new(0),
            rate_limit: RwLock::new(RateLimitState::new()),
            circuit_breaker: RwLock::new(CircuitBreakerState::new()),
            start_time: Instant::now(),
        }
    }

    pub fn log_request(&self, mut entry: RequestLog) -> u64 {
        let id = self.log_counter.fetch_add(1, Ordering::SeqCst) + 1;
        entry.id = id;
        self.logs.write().push(entry);
        id
    }

    pub fn get_logs(&self) -> Vec<RequestLog> {
        self.logs.read().clone()
    }

    pub fn get_last_log(&self) -> Option<RequestLog> {
        self.logs.read().last().cloned()
    }

    pub fn get_count(&self) -> u64 {
        self.logs.read().len() as u64
    }

    pub fn clear_logs(&self) {
        self.logs.write().clear();
        self.log_counter.store(0, Ordering::SeqCst);
    }

    /// check rate limit, returns (is_limited, remaining, reset_seconds)
    pub fn check_rate_limit(&self, _endpoint: &str) -> (bool, u64, u64) {
        if !self.profile.rate_limit.enabled {
            return (false, u64::MAX, 0);
        }

        let mut state = self.rate_limit.write();
        let now = Instant::now();
        let window_duration = std::time::Duration::from_secs(self.profile.rate_limit.window_seconds);
        let max_requests = self.profile.rate_limit.requests_per_window;

        // reset window if expired
        if now.duration_since(state.window_start) >= window_duration {
            state.reset();
        }

        state.request_count += 1;
        let remaining = max_requests.saturating_sub(state.request_count);
        let reset_secs = window_duration
            .saturating_sub(now.duration_since(state.window_start))
            .as_secs();

        let is_limited = state.request_count > max_requests;
        (is_limited, remaining, reset_secs)
    }

    pub fn reset_rate_limits(&self) {
        self.rate_limit.write().reset();
    }

    /// check if transient failure should occur
    pub fn should_transient_fail(&self) -> bool {
        if !self.profile.transient_failure.enabled {
            return false;
        }

        let elapsed = Instant::now().duration_since(self.start_time).as_secs();

        match self.profile.transient_failure.mode.as_str() {
            "duration" => {
                let cycle = self.profile.transient_failure.failure_duration_seconds
                    + self.profile.transient_failure.recovery_duration_seconds;
                let position = elapsed % cycle;
                position < self.profile.transient_failure.failure_duration_seconds
            }
            "random" => rand_check(self.profile.transient_failure.failure_probability),
            _ => false,
        }
    }

    /// calculate latency based on profile
    pub fn calculate_latency_ms(&self) -> u64 {
        if !self.profile.latency.enabled {
            return 0;
        }

        let base = self.profile.latency.base_latency_ms;
        let roll = rand_f64();

        let additional = if roll < 0.50 {
            self.profile.latency.p50_ms
        } else if roll < 0.95 {
            self.profile.latency.p95_ms
        } else {
            self.profile.latency.p99_ms
        };

        base + additional
    }

    /// check circuit breaker, returns (should_fail, is_in_outage)
    pub fn check_circuit_breaker(&self, endpoint: &str) -> (bool, bool) {
        if !self.profile.circuit_breaker.enabled {
            return (false, false);
        }

        if endpoint != self.profile.circuit_breaker.endpoint {
            return (false, false);
        }

        let mut state = self.circuit_breaker.write();
        let now = Instant::now();
        let outage_duration = std::time::Duration::from_secs(
            self.profile.circuit_breaker.outage_duration_seconds
        );

        // check if in outage and if it should end
        if let Some(outage_start) = state.outage_start {
            if now.duration_since(outage_start) >= outage_duration {
                state.reset();
                return (false, false);
            }
            return (true, true);
        }

        state.failure_count += 1;

        if state.failure_count >= self.profile.circuit_breaker.failures_before_outage {
            state.outage_start = Some(now);
            return (true, true);
        }

        (true, false)
    }

    pub fn reset_circuit_breakers(&self) {
        self.circuit_breaker.write().reset();
    }

    pub fn validate_token(&self, token: &str) -> bool {
        if !self.profile.auth.enabled {
            return true;
        }

        if self.profile.auth.valid_tokens.is_empty() {
            return token.len() > 10;
        }

        self.profile.auth.valid_tokens.contains(&token.to_string())
    }
}

fn rand_f64() -> f64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let state = RandomState::new();
    let mut hasher = state.build_hasher();
    hasher.write_u64(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64,
    );
    (hasher.finish() as f64) / (u64::MAX as f64)
}

fn rand_check(probability: f64) -> bool {
    rand_f64() < probability
}
