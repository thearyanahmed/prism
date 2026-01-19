//! log query endpoints for validation

use salvo::prelude::*;
use serde::Serialize;
use std::sync::Arc;

use crate::state::AppState;

#[derive(Serialize)]
struct CountResponse {
    total: u64,
}

/// GET /_logs - return all logged requests
#[handler]
pub async fn get_logs(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    let logs = state.get_logs();
    res.render(Json(logs));
}

/// GET /_logs/last - return most recent request
#[handler]
pub async fn get_last_log(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    match state.get_last_log() {
        Some(log) => res.render(Json(log)),
        None => {
            res.status_code(StatusCode::NOT_FOUND);
            res.render(Json(serde_json::json!({"error": "no logs recorded"})));
        }
    }
}

/// GET /_logs/count - return total request count
#[handler]
pub async fn get_log_count(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    let count = state.get_count();
    res.render(Json(CountResponse { total: count }));
}

/// DELETE /_logs - clear all logs
#[handler]
pub async fn clear_logs(depot: &mut Depot, res: &mut Response) {
    let state = depot.obtain::<Arc<AppState>>().unwrap();
    state.clear_logs();
    res.render(Json(serde_json::json!({"message": "logs cleared"})));
}
