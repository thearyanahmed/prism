//! test profile configuration

use serde::{Deserialize, Serialize};
use std::path::Path;

/// complete test profile configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub name: String,

    #[serde(default)]
    pub rate_limit: RateLimitConfig,

    #[serde(default)]
    pub transient_failure: TransientFailureConfig,

    #[serde(default)]
    pub latency: LatencyConfig,

    #[serde(default)]
    pub auth: AuthConfig,

    #[serde(default)]
    pub pagination: PaginationConfig,

    #[serde(default)]
    pub circuit_breaker: CircuitBreakerConfig,
}

/// rate limiting configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RateLimitConfig {
    pub enabled: bool,
    pub requests_per_window: u64,
    pub window_seconds: u64,
    pub include_headers: bool,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            requests_per_window: 100,
            window_seconds: 60,
            include_headers: true,
        }
    }
}

/// transient failure simulation (502, 503, etc)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransientFailureConfig {
    pub enabled: bool,
    /// HTTP status code to return during failure
    pub error_code: u16,
    /// how long failures persist (seconds)
    pub failure_duration_seconds: u64,
    /// time between failure windows (seconds)
    pub recovery_duration_seconds: u64,
    /// probability of failure (0.0 - 1.0) for random mode
    pub failure_probability: f64,
    /// mode: "duration" (fail for X seconds) or "random" (probabilistic)
    pub mode: String,
}

impl Default for TransientFailureConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            error_code: 503,
            failure_duration_seconds: 30,
            recovery_duration_seconds: 60,
            failure_probability: 0.1,
            mode: "duration".to_string(),
        }
    }
}

/// latency/timeout simulation
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LatencyConfig {
    pub enabled: bool,
    /// base latency added to all requests (ms)
    pub base_latency_ms: u64,
    /// p50 latency (ms)
    pub p50_ms: u64,
    /// p95 latency (ms)
    pub p95_ms: u64,
    /// p99 latency (ms) - occasional slow requests
    pub p99_ms: u64,
}

impl Default for LatencyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_latency_ms: 0,
            p50_ms: 50,
            p95_ms: 200,
            p99_ms: 1000,
        }
    }
}

/// authentication configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthConfig {
    pub enabled: bool,
    /// valid tokens (if empty, any token with len > 10 is valid)
    pub valid_tokens: Vec<String>,
    /// token expiry simulation - seconds until token "expires"
    pub token_ttl_seconds: u64,
    /// require auth on all endpoints (not just /auth/*)
    pub require_auth_globally: bool,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            valid_tokens: vec!["valid-token".to_string(), "test-token".to_string()],
            token_ttl_seconds: 3600,
            require_auth_globally: false,
        }
    }
}

/// pagination configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PaginationConfig {
    pub enabled: bool,
    /// default page size
    pub default_page_size: u64,
    /// max allowed page size
    pub max_page_size: u64,
    /// total items in mock dataset
    pub total_items: u64,
    /// style: "offset" or "cursor"
    pub style: String,
}

impl Default for PaginationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            default_page_size: 20,
            max_page_size: 100,
            total_items: 150,
            style: "offset".to_string(),
        }
    }
}

/// circuit breaker test configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CircuitBreakerConfig {
    pub enabled: bool,
    /// number of consecutive failures before "outage"
    pub failures_before_outage: u64,
    /// how long the outage lasts (seconds)
    pub outage_duration_seconds: u64,
    /// endpoint that triggers circuit breaker behavior
    pub endpoint: String,
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            failures_before_outage: 5,
            outage_duration_seconds: 30,
            endpoint: "/unstable".to_string(),
        }
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "default".to_string(),
            rate_limit: RateLimitConfig::default(),
            transient_failure: TransientFailureConfig::default(),
            latency: LatencyConfig::default(),
            auth: AuthConfig::default(),
            pagination: PaginationConfig::default(),
            circuit_breaker: CircuitBreakerConfig::default(),
        }
    }
}

impl Profile {
    /// load profile from TOML file
    pub fn load(path: &Path) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read profile file: {}", e))?;

        let mut profile: Profile = toml::from_str(&content)
            .map_err(|e| format!("failed to parse profile: {}", e))?;

        // set name from filename if not specified
        if profile.name.is_empty() {
            if let Some(stem) = path.file_stem() {
                profile.name = stem.to_string_lossy().to_string();
            }
        }

        Ok(profile)
    }

    /// load profile by name from profiles directory
    pub fn load_by_name(name: &str, profiles_dir: &Path) -> Result<Self, String> {
        let path = profiles_dir.join(format!("{}.toml", name));
        if path.exists() {
            Self::load(&path)
        } else {
            Err(format!("profile '{}' not found at {:?}", name, path))
        }
    }
}
