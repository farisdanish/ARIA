use std::sync::Arc;

use axum::{
    extract::{MatchedPath, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use prometheus_client::{
    encoding::{EncodeLabelSet, text::encode},
    metrics::{counter::Counter, family::Family},
    registry::Registry,
};
use tracing_subscriber::{EnvFilter, fmt};

use crate::state::AppState;

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct HttpLabels {
    pub method: String,
    pub path: String,
    pub status: u16,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct JobLabels {
    pub kind: String,
    pub outcome: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct MlLabels {
    pub outcome: String,
}

pub struct AppMetrics {
    registry: Registry,
    pub http_requests_total: Family<HttpLabels, Counter>,
    pub jobs_processed_total: Family<JobLabels, Counter>,
    pub ml_requests_total: Family<MlLabels, Counter>,
}

impl AppMetrics {
    pub fn new() -> Self {
        let mut registry = Registry::default();
        let http_requests_total = Family::<HttpLabels, Counter>::default();
        let jobs_processed_total = Family::<JobLabels, Counter>::default();
        let ml_requests_total = Family::<MlLabels, Counter>::default();

        registry.register(
            "http_requests",
            "Total HTTP requests handled by ARIA Rust backend",
            http_requests_total.clone(),
        );
        registry.register(
            "jobs_processed",
            "Total background jobs processed by ARIA Rust worker",
            jobs_processed_total.clone(),
        );
        registry.register(
            "ml_requests",
            "Total requests sent to the Python ML recognition service",
            ml_requests_total.clone(),
        );

        Self {
            registry,
            http_requests_total,
            jobs_processed_total,
            ml_requests_total,
        }
    }

    pub fn encode_metrics(&self) -> String {
        let mut buffer = String::new();
        let _ = encode(&mut buffer, &self.registry);
        buffer
    }

    pub fn record_job(&self, kind: &str, outcome: &str) {
        self.jobs_processed_total
            .get_or_create(&JobLabels {
                kind: kind.to_string(),
                outcome: outcome.to_string(),
            })
            .inc();
    }

    pub fn record_ml(&self, outcome: &str) {
        self.ml_requests_total
            .get_or_create(&MlLabels {
                outcome: outcome.to_string(),
            })
            .inc();
    }
}

impl Default for AppMetrics {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn track_http_metrics(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().as_str().to_string();
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "<unmatched>".to_string());

    let response = next.run(req).await;
    let status = response.status().as_u16();

    state
        .metrics
        .http_requests_total
        .get_or_create(&HttpLabels {
            method,
            path,
            status,
        })
        .inc();

    response
}

pub async fn attach_security_headers(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert_with(|| HeaderValue::from_static("nosniff"));
    headers
        .entry(header::X_FRAME_OPTIONS)
        .or_insert_with(|| HeaderValue::from_static("SAMEORIGIN"));
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert_with(|| HeaderValue::from_static("strict-origin-when-cross-origin"));
    response
}

pub async fn metrics_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Response {
    if let Some(expected) = state.config.metrics_token.as_deref() {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .unwrap_or("");
        if !crate::middleware::auth::constant_time_eq(provided, expected) {
            return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    }
    let body = state.metrics.encode_metrics();
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    )
        .into_response()
}

/// Initialize structured JSON tracing with optional OTLP endpoint hook.
pub fn init_tracing(otel_endpoint: Option<&str>) {
    if let Some(endpoint) = otel_endpoint {
        tracing::info!(
            otel_endpoint = endpoint,
            "OTLP endpoint configured (enable cargo feature `otel` for active OTLP span export)"
        );
    }

    let _ = fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .json()
        .try_init();
}

pub fn shared_metrics() -> Arc<AppMetrics> {
    Arc::new(AppMetrics::new())
}
