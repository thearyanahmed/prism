//! mock API endpoints for testing client implementations

use salvo::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;

use crate::state::AppState;

/// mock user resource
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct SlowQuery {
    pub delay_ms: Option<u64>,
}

/// GET /health - simple health check
#[handler]
pub async fn health(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    res.render(Json(serde_json::json!({
        "status": "ok",
        "service": "prism",
        "profile": state.profile.name
    })));
}

/// GET /_profile - return current profile configuration
#[handler]
pub async fn get_profile(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    res.render(Json(&state.profile));
}

/// POST /_reset - reset all state (rate limits, circuit breakers, logs)
#[handler]
pub async fn reset_state(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    state.reset_rate_limits();
    state.reset_circuit_breakers();
    state.clear_logs();
    res.render(Json(serde_json::json!({"message": "state reset"})));
}

/// GET /users/:id - return mock user
#[handler]
pub async fn get_user(req: &mut Request, depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();

    // apply latency from profile
    let latency = state.calculate_latency_ms();
    if latency > 0 {
        sleep(Duration::from_millis(latency)).await;
    }

    // check transient failure
    if state.should_transient_fail() {
        let code = state.profile.transient_failure.error_code;
        res.status_code(StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE));
        res.render(Json(serde_json::json!({"error": "service temporarily unavailable"})));
        return;
    }

    let id: i64 = req.param("id").unwrap_or(0);

    if id == 9999 {
        res.status_code(StatusCode::NOT_FOUND);
        res.render(Json(serde_json::json!({"error": "user not found"})));
        return;
    }

    let user = User {
        id,
        name: format!("User{}", id),
        email: format!("user{}@example.com", id),
    };

    res.render(Json(user));
}

/// POST /users - create mock user
#[handler]
pub async fn create_user(req: &mut Request, depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();

    // apply latency
    let latency = state.calculate_latency_ms();
    if latency > 0 {
        sleep(Duration::from_millis(latency)).await;
    }

    // check transient failure
    if state.should_transient_fail() {
        let code = state.profile.transient_failure.error_code;
        res.status_code(StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE));
        res.render(Json(serde_json::json!({"error": "service temporarily unavailable"})));
        return;
    }

    let body: Result<CreateUserRequest, _> = req.parse_json().await;

    match body {
        Ok(data) => {
            let user = User {
                id: 1,
                name: data.name,
                email: data.email,
            };
            res.status_code(StatusCode::CREATED);
            res.render(Json(user));
        }
        Err(_) => {
            res.status_code(StatusCode::BAD_REQUEST);
            res.render(Json(serde_json::json!({"error": "invalid request body"})));
        }
    }
}

/// GET /error/:code - return specified HTTP error
#[handler]
pub async fn return_error(req: &mut Request, res: &mut Response) {
    let code: u16 = req.param("code").unwrap_or(500);

    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    res.status_code(status);
    res.render(Json(serde_json::json!({
        "error": status.canonical_reason().unwrap_or("Unknown Error"),
        "code": code
    })));
}

/// GET /slow - respond after delay (test timeouts)
#[handler]
pub async fn slow_response(req: &mut Request, depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    let query: SlowQuery = req.parse_queries().unwrap_or(SlowQuery { delay_ms: None });

    // use query param or profile latency
    let delay = query.delay_ms.unwrap_or_else(|| {
        if state.profile.latency.enabled {
            state.calculate_latency_ms()
        } else {
            5000
        }
    });

    sleep(Duration::from_millis(delay)).await;

    res.render(Json(serde_json::json!({
        "message": "slow response complete",
        "delay_ms": delay
    })));
}

/// GET /flaky - uses transient failure from profile
#[handler]
pub async fn flaky_endpoint(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();

    // apply latency
    let latency = state.calculate_latency_ms();
    if latency > 0 {
        sleep(Duration::from_millis(latency)).await;
    }

    if state.should_transient_fail() {
        let code = state.profile.transient_failure.error_code;
        res.status_code(StatusCode::from_u16(code).unwrap_or(StatusCode::SERVICE_UNAVAILABLE));
        res.render(Json(serde_json::json!({"error": "temporary failure"})));
    } else {
        res.render(Json(serde_json::json!({"message": "success"})));
    }
}

/// GET /rate-limited - profile-driven rate limiting with proper headers
#[handler]
pub async fn rate_limited(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    let (is_limited, remaining, reset_secs) = state.check_rate_limit("rate-limited");

    // add rate limit headers if configured
    if state.profile.rate_limit.include_headers {
        let limit = state.profile.rate_limit.requests_per_window;
        res.add_header("X-RateLimit-Limit", limit.to_string(), true).ok();
        res.add_header("X-RateLimit-Remaining", remaining.to_string(), true).ok();
        res.add_header("X-RateLimit-Reset", reset_secs.to_string(), true).ok();
    }

    if is_limited {
        res.status_code(StatusCode::TOO_MANY_REQUESTS);
        res.add_header("Retry-After", reset_secs.to_string(), true).ok();
        res.render(Json(serde_json::json!({
            "error": "rate limit exceeded",
            "retry_after": reset_secs
        })));
    } else {
        res.render(Json(serde_json::json!({
            "message": "ok",
            "remaining": remaining
        })));
    }
}

/// GET /auth/protected - profile-driven auth validation
#[handler]
pub async fn protected_endpoint(req: &mut Request, depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    let auth_header = req.header::<String>("authorization");

    match auth_header {
        Some(header) if header.starts_with("Bearer ") => {
            let token = header.trim_start_matches("Bearer ");
            if state.validate_token(token) {
                res.render(Json(serde_json::json!({
                    "message": "authenticated",
                    "user": "test-user"
                })));
            } else {
                res.status_code(StatusCode::UNAUTHORIZED);
                res.render(Json(serde_json::json!({"error": "invalid token"})));
            }
        }
        _ => {
            res.status_code(StatusCode::UNAUTHORIZED);
            res.render(Json(serde_json::json!({"error": "missing or invalid authorization header"})));
        }
    }
}

/// GET /unstable - circuit breaker test endpoint
#[handler]
pub async fn unstable_endpoint(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();

    // apply latency
    let latency = state.calculate_latency_ms();
    if latency > 0 {
        sleep(Duration::from_millis(latency)).await;
    }

    let (should_fail, in_outage) = state.check_circuit_breaker("/unstable");

    if should_fail {
        res.status_code(StatusCode::SERVICE_UNAVAILABLE);
        res.render(Json(serde_json::json!({
            "error": "service unavailable",
            "in_outage": in_outage
        })));
    } else {
        res.render(Json(serde_json::json!({
            "message": "ok",
            "stable": true
        })));
    }
}
