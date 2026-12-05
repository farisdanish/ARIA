use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};

use crate::{error::AppError, state::AppState};

const MAX_PROXY_BODY_BYTES: usize = 10 * 1024 * 1024;

/// Reverse-proxy unmigrated HTML routes to `FLASK_UPSTREAM_URL` during incremental staging rollout.
pub async fn proxy_fallback(
    State(state): State<AppState>,
    req: Request,
) -> Result<Response, AppError> {
    let Some(upstream_base) = state.config.flask_upstream_url.as_deref() else {
        return Err(AppError::NotFound("route not found".to_string()));
    };

    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let target_url = format!("{}{}", upstream_base.trim_end_matches('/'), path_and_query);

    let method = req.method().clone();
    let req_headers = req.headers().clone();
    let body_bytes = to_bytes(req.into_body(), MAX_PROXY_BODY_BYTES)
        .await
        .map_err(|e| AppError::Validation(format!("request body too large or unreadable: {e}")))?;

    let mut upstream_req = state
        .http_client
        .request(method, &target_url)
        .body(body_bytes);

    for (name, value) in &req_headers {
        if *name != header::HOST {
            upstream_req = upstream_req.header(name, value);
        }
    }

    let upstream_resp = upstream_req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("upstream flask proxy error: {e}")))?;

    let status =
        StatusCode::from_u16(upstream_resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let resp_headers = upstream_resp.headers().clone();
    let resp_bytes = upstream_resp
        .bytes()
        .await
        .map_err(|e| AppError::BadGateway(format!("upstream flask body read error: {e}")))?;

    let mut builder = Response::builder().status(status);
    for (name, value) in &resp_headers {
        if *name != header::TRANSFER_ENCODING && *name != header::CONTENT_LENGTH {
            builder = builder.header(name, value);
        }
    }

    builder
        .body(Body::from(resp_bytes))
        .map_err(|e| AppError::Internal(format!("failed to construct proxy response: {e}")))
        .map(IntoResponse::into_response)
}
