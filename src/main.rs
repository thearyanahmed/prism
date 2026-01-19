mod handlers;
mod profile;
mod state;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use clap::Parser;
use salvo::prelude::*;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use handlers::{logs, mock};
use profile::Profile;
use state::{AppState, RequestLog};

#[derive(Parser, Debug)]
#[command(name = "prism", about = "Mock API server for testing")]
struct Args {
    /// profile name to load (looks in ./profiles/<name>.toml)
    #[arg(short, long, env = "PROFILE", default_value = "default")]
    profile: String,

    /// custom profiles directory
    #[arg(long, env = "PROFILES_DIR", default_value = "./profiles")]
    profiles_dir: PathBuf,

    /// port to listen on
    #[arg(long, env = "PORT", default_value = "8080")]
    port: u16,
}

/// middleware to log all requests to shared state
struct RequestLogger;

#[handler]
impl RequestLogger {
    async fn handle(
        &self,
        req: &mut Request,
        depot: &mut Depot,
        res: &mut Response,
        ctrl: &mut FlowCtrl,
    ) {
        let start = Instant::now();
        let method = req.method().to_string();
        let path = req.uri().path().to_string();
        let query = req.uri().query().map(|s| s.to_string());

        // capture headers
        let mut headers = HashMap::new();
        for (name, value) in req.headers() {
            if let Ok(v) = value.to_str() {
                headers.insert(name.to_string(), v.to_string());
            }
        }

        // capture body (for POST/PUT/PATCH)
        let body = if matches!(req.method(), &salvo::http::Method::POST
            | &salvo::http::Method::PUT
            | &salvo::http::Method::PATCH)
        {
            req.payload().await.ok().map(|b| {
                String::from_utf8_lossy(&b).to_string()
            })
        } else {
            None
        };

        // skip logging for internal endpoints
        if path.starts_with("/_") {
            ctrl.call_next(req, depot, res).await;
            return;
        }

        // process request
        ctrl.call_next(req, depot, res).await;

        let elapsed = start.elapsed().as_millis() as u64;
        let status = res.status_code.unwrap_or(StatusCode::OK).as_u16();

        // log to state
        if let Ok(state) = depot.obtain::<Arc<AppState>>() {
            let entry = RequestLog {
                id: 0,
                timestamp: Utc::now(),
                method,
                path: path.clone(),
                query,
                headers,
                body,
                response_status: status,
                response_time_ms: elapsed,
            };
            state.log_request(entry);
            tracing::debug!(path = %path, status = %status, elapsed_ms = %elapsed, "request logged");
        }
    }
}

/// inject shared state into depot
struct StateInjector(Arc<AppState>);

#[handler]
impl StateInjector {
    async fn handle(&self, _req: &mut Request, depot: &mut Depot, _res: &mut Response, ctrl: &mut FlowCtrl) {
        depot.inject(self.0.clone());
        ctrl.call_next(_req, depot, _res).await;
    }
}

fn build_router() -> Router {
    Router::new()
        // mock API endpoints
        .push(Router::with_path("health").get(mock::health))
        .push(Router::with_path("users/{id}").get(mock::get_user))
        .push(Router::with_path("users").post(mock::create_user))
        .push(Router::with_path("error/{code}").get(mock::return_error))
        .push(Router::with_path("slow").get(mock::slow_response))
        .push(Router::with_path("flaky").get(mock::flaky_endpoint))
        .push(Router::with_path("rate-limited").get(mock::rate_limited))
        .push(Router::with_path("auth/protected").get(mock::protected_endpoint))
        .push(Router::with_path("unstable").get(mock::unstable_endpoint))
        // internal endpoints
        .push(Router::with_path("_profile").get(mock::get_profile))
        .push(Router::with_path("_reset").post(mock::reset_state))
        // log query endpoints
        .push(Router::with_path("_logs").get(logs::get_logs).delete(logs::clear_logs))
        .push(Router::with_path("_logs/last").get(logs::get_last_log))
        .push(Router::with_path("_logs/count").get(logs::get_log_count))
}

#[tokio::main]
async fn main() {
    // init tracing
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(tracing_subscriber::EnvFilter::from_default_env()
            .add_directive("prism=debug".parse().unwrap()))
        .init();

    let args = Args::parse();

    // load profile
    let profile = match Profile::load_by_name(&args.profile, &args.profiles_dir) {
        Ok(p) => {
            tracing::info!(profile = %p.name, "loaded profile");
            p
        }
        Err(e) => {
            tracing::warn!(error = %e, "failed to load profile, using defaults");
            Profile::default()
        }
    };

    let state = Arc::new(AppState::new(profile));

    let router = Router::new()
        .hoop(StateInjector(state))
        .hoop(RequestLogger)
        .push(build_router());

    let addr = format!("0.0.0.0:{}", args.port);
    tracing::info!(addr = %addr, "prism starting");

    let acceptor = TcpListener::new(&addr).bind().await;
    Server::new(acceptor).serve(router).await;
}
