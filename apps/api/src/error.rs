use axum::Json;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use hope_core::{ApiError, SuccessEnvelope, error_envelope};
use serde_json::Value;

pub struct ApiOk(pub SuccessEnvelope<Value>);

impl ApiOk {
    pub fn new(request_id: &str, data: Value) -> Self {
        Self(hope_core::response::ok(request_id, data))
    }
}

impl IntoResponse for ApiOk {
    fn into_response(self) -> Response {
        // 单对象成功响应携带 ETag（基于 row_version），供 If-Match 版本控制使用。
        let etag = self
            .0
            .data
            .get("row_version")
            .and_then(|v| v.as_i64())
            .map(|v| format!("\"{v}\""));
        let mut resp = (axum::http::StatusCode::OK, Json(self.0)).into_response();
        if let Some(etag) = etag
            && let Ok(value) = HeaderValue::from_str(&etag)
        {
            resp.headers_mut().insert(header::ETAG, value);
        }
        resp
    }
}

pub struct ApiErr {
    pub request_id: String,
    pub error: ApiError,
}

impl ApiErr {
    pub fn new(request_id: impl Into<String>, error: ApiError) -> Self {
        Self {
            request_id: request_id.into(),
            error,
        }
    }
}

impl From<ApiError> for ApiErr {
    fn from(error: ApiError) -> Self {
        Self {
            request_id: String::new(),
            error,
        }
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        let status = axum::http::StatusCode::from_u16(self.error.status)
            .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        let retry_after = if self.error.code == "10_050_REMIND_LIMIT" {
            self.error
                .details
                .as_deref()
                .and_then(|d| d.get("retry_after_secs"))
                .and_then(Value::as_u64)
        } else {
            None
        };
        let body = error_envelope(self.request_id, &self.error);
        let mut resp = (status, Json(body)).into_response();
        if let Some(secs) = retry_after
            && let Ok(value) = HeaderValue::from_str(&secs.to_string())
        {
            resp.headers_mut().insert(header::RETRY_AFTER, value);
        }
        resp
    }
}

pub type ApiResult<T = ApiOk> = Result<T, ApiErr>;

pub fn map_err(request_id: &str, err: ApiError) -> ApiErr {
    ApiErr::new(request_id, err)
}
