use serde::Serialize;
use serde_json::Value;

use crate::error::{ApiError, FieldError};

#[derive(Debug, Serialize)]
pub struct SuccessEnvelope<T: Serialize> {
    pub request_id: String,
    pub code: &'static str,
    pub message: &'static str,
    pub status: &'static str,
    pub data: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
}

#[derive(Debug, Serialize)]
pub struct ErrorEnvelope {
    pub request_id: String,
    pub code: String,
    pub message: String,
    pub status: &'static str,
    pub data: Option<()>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Page {
    pub has_more: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    /// 可选总数（仅部分列表返回，如收藏列表）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

pub type ApiResponse<T> = SuccessEnvelope<T>;

pub fn ok<T: Serialize>(request_id: impl Into<String>, data: T) -> SuccessEnvelope<T> {
    SuccessEnvelope {
        request_id: request_id.into(),
        code: "OK",
        message: "成功",
        status: "success",
        data,
        page: None,
    }
}

pub fn ok_page<T: Serialize>(
    request_id: impl Into<String>,
    data: T,
    page: Page,
) -> SuccessEnvelope<T> {
    SuccessEnvelope {
        request_id: request_id.into(),
        code: "OK",
        message: "成功",
        status: "success",
        data,
        page: Some(page),
    }
}

pub fn accepted<T: Serialize>(request_id: impl Into<String>, data: T) -> SuccessEnvelope<T> {
    SuccessEnvelope {
        request_id: request_id.into(),
        code: "OK",
        message: "已受理",
        status: "accepted",
        data,
        page: None,
    }
}

pub fn error_envelope(request_id: impl Into<String>, err: &ApiError) -> ErrorEnvelope {
    ErrorEnvelope {
        request_id: request_id.into(),
        code: err.code.clone(),
        message: err.message.clone(),
        status: "failed",
        data: None,
        errors: err.errors.clone(),
        details: err.details.as_deref().cloned(),
    }
}
