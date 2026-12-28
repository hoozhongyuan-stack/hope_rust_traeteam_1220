use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hope_core::ApiError;
use tracing::info;

use crate::error::ApiErr;
use crate::extract::RequestCtx;
use crate::state::AppState;

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(axum::http::header::COOKIE)?;
    let text = value.to_str().ok()?;
    for part in text.split(';') {
        let part = part.trim();
        if let Some(token) = part.strip_prefix("hope_session=")
            && !token.is_empty()
        {
            return Some(token.to_string());
        }
    }
    None
}

fn has_bearer(headers: &HeaderMap) -> bool {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("Bearer ") && !t.trim()[7..].trim().is_empty())
}

/// 私密响应禁止共享缓存：客户门户、公开知识原文与全部 AI 会话/记录/动作接口统一 `Cache-Control: no-store`。
fn is_private_no_store_path(path: &str) -> bool {
    path.starts_with("/api/v1/portal/")
        || path.starts_with("/api/v1/public/knowledge/")
        || path.starts_with("/api/v1/public/ai/")
        || path.starts_with("/api/v1/staff/ai/")
        || path.starts_with("/api/v1/staff/me/ai/")
        || path.starts_with("/api/v1/staff/records/ai-")
        || path.starts_with("/api/v1/staff/actions/ai-")
        || path.starts_with("/api/v1/staff/definitions/ai-")
}

fn apply_private_no_store(path: &str, response: &mut Response) {
    if !is_private_no_store_path(path) {
        return;
    }
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    response.headers_mut().insert(
        axum::http::header::PRAGMA,
        HeaderValue::from_static("no-cache"),
    );
}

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

    // CSRF：Cookie 会话的写操作必须携带与当前会话令牌匹配的 X-CSRF-Token（Bearer 令牌不受 Cookie CSRF 影响）。
    let is_write = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let csrf_exempt = path == "/api/v1/auth/sessions"
        || path == "/api/v1/auth/sessions/verify"
        || path == "/api/v1/auth/password/complete"
        || path == "/api/v1/auth/site-codes/exchange";
    if is_write
        && !csrf_exempt
        && !has_bearer(req.headers())
        && let Some(token) = cookie_token(req.headers())
    {
        let expected = hope_iam::csrf_token_for(&token);
        let provided = req
            .headers()
            .get("X-CSRF-Token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if provided != expected {
            let mut resp = ApiErr::new(
                &incoming,
                ApiError::new(403, "CSRF_FAILED", "缺少或无效的 CSRF 令牌"),
            )
            .into_response();
            apply_private_no_store(&path, &mut resp);
            return resp;
        }
    }

    let started = Instant::now();
    let mut response = next.run(req).await;
    let status = response.status().as_u16();
    let elapsed = started.elapsed().as_millis();
    apply_private_no_store(&path, &mut response);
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
