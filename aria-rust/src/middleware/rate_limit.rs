use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::state::AppState;

fn client_ip(req: &Request) -> String {
    let peer_ip = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|ci| ci.0.ip());

    let trust_xff = peer_ip.map(|ip| ip.is_loopback()).unwrap_or(false);
    if trust_xff
        && let Some(xff) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
        && let Some(first) = xff.split(',').next().map(str::trim)
        && !first.is_empty()
    {
        return first.to_string();
    }

    peer_ip
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

fn route_bucket(path: &str) -> (&'static str, u64, u64) {
    // (bucket_name, max_requests, window_secs)
    if path == "/api/auth/login" || path == "/login" {
        ("login", 10, 60)
    } else if path == "/api/auth/check-id" {
        ("check_id", 20, 60)
    } else if path == "/api/recognize_frame" {
        ("face_recog", 5, 60)
    } else if path == "/process_scanner_frame" {
        ("face_enroll", 30, 60)
    } else if path.starts_with("/demo/") {
        ("demo", 10, 60)
    } else {
        ("default", 120, 60)
    }
}

/// Valkey-backed fixed-window HTTP rate limiter.
/// Enabled via `RATE_LIMIT_ENABLED=true` (default in `from_env()`; disabled in unit defaults).
pub async fn enforce_rate_limit(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if !state.config.rate_limit_enabled {
        return next.run(req).await;
    }

    let path = req.uri().path();
    if path == "/health/live"
        || path == "/health/ready"
        || path == "/metrics"
        || path == "/api/ui/pulse"
        || path.starts_with("/static/")
    {
        return next.run(req).await;
    }

    let ip = client_ip(&req);
    let (bucket, limit, window_secs) = route_bucket(path);
    let key = format!("aria:rl:{bucket}:{ip}");

    if let Ok(mut conn) = state.valkey.get_multiplexed_async_connection().await {
        let count: redis::RedisResult<u64> =
            redis::cmd("INCR").arg(&key).query_async(&mut conn).await;
        if let Ok(current) = count {
            if current == 1 {
                let _: redis::RedisResult<i64> = redis::cmd("EXPIRE")
                    .arg(&key)
                    .arg(window_secs)
                    .query_async(&mut conn)
                    .await;
            }
            if current > limit {
                let mut resp = (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({
                        "error": "rate_limit_exceeded",
                        "message": "Too many requests; please try again later."
                    })),
                )
                    .into_response();
                if let Ok(val) = HeaderValue::from_str(&window_secs.to_string()) {
                    resp.headers_mut().insert(header::RETRY_AFTER, val);
                }
                return resp;
            }
        }
    }

    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    #[test]
    fn trusts_xff_only_from_loopback_peer() {
        let mut req = Request::builder()
            .uri("/")
            .header("x-forwarded-for", "203.0.113.10, 10.0.0.1")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                44321,
            )));
        assert_eq!(client_ip(&req), "203.0.113.10");

        let mut external = Request::builder()
            .uri("/")
            .header("x-forwarded-for", "203.0.113.10")
            .body(Body::empty())
            .unwrap();
        external
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::new(198, 51, 100, 5)),
                44321,
            )));
        assert_eq!(client_ip(&external), "198.51.100.5");
    }

    #[test]
    fn default_bucket_allows_normal_browsing() {
        assert_eq!(route_bucket("/"), ("default", 120, 60));
        assert_eq!(route_bucket("/login"), ("login", 10, 60));
        assert_eq!(
            route_bucket("/process_scanner_frame"),
            ("face_enroll", 30, 60)
        );
    }
}
