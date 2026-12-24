use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct FieldError {
    pub field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<u32>,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub errors: Vec<FieldError>,
}

pub type AppResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            errors: Vec::new(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, "BAD_REQUEST", message)
    }

    pub fn unauthenticated() -> Self {
        Self::new(401, "UNAUTHENTICATED", "身份或凭证失效")
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(403, "FORBIDDEN", message)
    }

    pub fn not_found() -> Self {
        Self::new(404, "NOT_FOUND", "目标不存在或不可见")
    }

    pub fn conflict(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(409, code, message)
    }

    pub fn key_conflict() -> Self {
        Self::new(409, "KEY_CONFLICT", "幂等键内容冲突")
    }

    pub fn stale_version() -> Self {
        Self::new(412, "STALE_VERSION", "原版本失效，请重新读取后提交")
    }

    pub fn version_required() -> Self {
        Self::new(428, "VERSION_REQUIRED", "缺少原版本")
    }

    pub fn invalid_field(field: impl Into<String>, message: impl Into<String>) -> Self {
        let field = field.into();
        Self {
            status: 422,
            code: "INVALID_FIELD".into(),
            message: "业务参数校验失败".into(),
            errors: vec![FieldError {
                field,
                row: None,
                code: "INVALID_FIELD".into(),
                message: message.into(),
            }],
        }
    }

    pub fn state_conflict(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(422, code, message)
    }

    pub fn guard(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(409, code, message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(503, "UNAVAILABLE", message)
    }

    pub fn internal(detail: impl std::fmt::Display) -> Self {
        tracing::error!(error = %detail, "internal error");
        Self::new(500, "INTERNAL", "服务内部错误")
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.status, self.code, self.message)
    }
}

impl std::error::Error for ApiError {}
