use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;
use tracing::info;

use crate::extract::RequestCtx;
use crate::state::AppState;

pub async fn request_context(
    State(_state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let incoming = req
        .headers()
        .get("X-Request-ID")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| uuid::Uuid::parse_str(v.trim()).ok())
        .map(|u| u.to_string())
        .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
    req.extensions_mut().insert(RequestCtx {
        request_id: incoming.clone(),
    });
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let started = Instant::now();
    let mut response = next.run(req).await;
    let status = response.status().as_u16();
    let elapsed = started.elapsed().as_millis();
    if let Ok(value) = HeaderValue::from_str(&incoming) {
        response.headers_mut().insert("X-Request-ID", value);
    }
    info!(
        request_id = %incoming,
        method = %method,
        path = %path,
        status = status,
        duration_ms = elapsed,
        "http request"
    );
    response
}
