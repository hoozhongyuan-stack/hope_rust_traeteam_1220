use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use hope_core::{ApiError, Principal};
use serde::de::DeserializeOwned;

use crate::error::ApiErr;
use crate::state::AppState;

#[derive(Clone, Debug)]
pub struct RequestCtx {
    pub request_id: String,
}

impl<S> FromRequestParts<S> for RequestCtx
where
    S: Send + Sync,
{
    type Rejection = ApiErr;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let request_id = parts
            .extensions
            .get::<RequestCtx>()
            .map(|c| c.request_id.clone())
            .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        Ok(RequestCtx { request_id })
    }
}

/// 自定义 JSON 提取器：拒绝未声明字段，错误统一为公共错误响应。
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Response;

    async fn from_request(req: Request, _state: &S) -> Result<Self, Self::Rejection> {
        let request_id = req
            .extensions()
            .get::<RequestCtx>()
            .map(|c| c.request_id.clone())
            .unwrap_or_default();
        let bytes = axum::body::to_bytes(req.into_body(), 2 * 1024 * 1024)
            .await
            .map_err(|_| {
                ApiErr::new(
                    request_id.clone(),
                    ApiError::bad_request("请求体过大或读取失败"),
                )
                .into_response()
            })?;
        if bytes.is_empty() {
            return Err(
                ApiErr::new(request_id, ApiError::bad_request("缺少请求体")).into_response()
            );
        }
        serde_json::from_slice::<T>(&bytes)
            .map(ApiJson)
            .map_err(|e| {
                ApiErr::new(
                    request_id,
                    ApiError::bad_request(format!("请求体格式或字段非法: {e}")),
                )
                .into_response()
            })
    }
}

pub struct ApiQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for ApiQuery<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let request_id = parts
            .extensions
            .get::<RequestCtx>()
            .map(|c| c.request_id.clone())
            .unwrap_or_default();
        let query = parts.uri.query().unwrap_or("");
        serde_urlencoded::from_str::<T>(query)
            .map(ApiQuery)
            .map_err(|e| {
                ApiErr::new(
                    request_id,
                    ApiError::bad_request(format!("查询参数非法: {e}")),
                )
                .into_response()
            })
    }
}

/// 认证提取器：从 Bearer 令牌或受保护 Cookie 解析服务端会话。
pub struct Auth(pub Principal);

impl<S> FromRequestParts<S> for Auth
where
    S: Send + Sync + AsRef<AppState>,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let request_id = parts
            .extensions
            .get::<RequestCtx>()
            .map(|c| c.request_id.clone())
            .unwrap_or_default();
        let token = extract_token(&parts.headers).ok_or_else(|| {
            ApiErr::new(request_id.clone(), ApiError::unauthenticated()).into_response()
        })?;
        let app = state.as_ref();
        let now = app.now();
        match hope_iam::authenticate(&app.pool, &token, now).await {
            Ok(principal) => Ok(Auth(principal)),
            Err(err) => Err(ApiErr::new(request_id, err).into_response()),
        }
    }
}

pub fn extract_token(headers: &axum::http::HeaderMap) -> Option<String> {
    if let Some(value) = headers.get(axum::http::header::AUTHORIZATION)
        && let Ok(text) = value.to_str()
        && let Some(token) = text.strip_prefix("Bearer ")
        && !token.trim().is_empty()
    {
        return Some(token.trim().to_string());
    }
    if let Some(value) = headers.get(axum::http::header::COOKIE)
        && let Ok(text) = value.to_str()
    {
        for part in text.split(';') {
            let part = part.trim();
            if let Some(token) = part.strip_prefix("hope_session=")
                && !token.is_empty()
            {
                return Some(token.to_string());
            }
        }
    }
    None
}

pub fn header_str<'a>(headers: &'a axum::http::HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// 读取指定名称的 Cookie 值（按名称精确匹配，不与其他 Cookie 混用）。
pub fn extract_cookie(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    let value = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for part in value.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=')
            && k.trim() == name
        {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}
