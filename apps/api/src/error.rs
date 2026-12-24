use axum::Json;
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
        (axum::http::StatusCode::OK, Json(self.0)).into_response()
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
        let body = error_envelope(self.request_id, &self.error);
        (status, Json(body)).into_response()
    }
}

pub type ApiResult<T = ApiOk> = Result<T, ApiErr>;

pub fn map_err(request_id: &str, err: ApiError) -> ApiErr {
    ApiErr::new(request_id, err)
}
