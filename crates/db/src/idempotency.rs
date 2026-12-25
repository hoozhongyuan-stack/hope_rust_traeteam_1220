use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub enum Claim {
    New,
    Replay {
        object_type: Option<String>,
        object_id: Option<Uuid>,
        /// 首响应 data 快照（BE-B2-IDEM-REPLAY-01）：与首响应同形，重放直接返回。
        response_snapshot: Option<Value>,
    },
}

/// 幂等凭据查询行：(payload_hash, status, object_type, object_id, response_snapshot)。
type StoredRequest = (String, String, Option<String>, Option<Uuid>, Option<Value>);

/// 完成写事务所需信息（避免参数过多）。
pub struct Completion<'a> {
    pub principal_key: &'a str,
    pub action: &'a str,
    pub request_key: &'a str,
    pub object_type: &'a str,
    pub object_id: Uuid,
    pub response_snapshot: Option<&'a Value>,
    pub now: DateTime<Utc>,
}

pub fn payload_hash<T: Serialize>(payload: &T) -> AppResult<String> {
    let bytes = serde_json::to_vec(payload).map_err(ApiError::internal)?;
    let digest = Sha256::digest(&bytes);
    Ok(hex::encode(digest))
}

pub fn validate_key(key: &str) -> AppResult<()> {
    if key.trim().is_empty() || key.chars().count() > 96 {
        return Err(ApiError::invalid_field(
            "Idempotency-Key",
            "幂等键必填且不超过 96 字符",
        ));
    }
    Ok(())
}

/// 在同一事务内登记幂等凭据；重复提交相同内容返回原对象标识，不重复执行。
pub async fn claim(
    tx: &mut Transaction<'_, Postgres>,
    principal_key: &str,
    action: &str,
    request_key: &str,
    hash: &str,
    now: DateTime<Utc>,
) -> AppResult<Claim> {
    validate_key(request_key)?;
    let inserted: Option<Uuid> = sqlx::query_scalar(
        r#"
        INSERT INTO sys_request
            (principal_key, action, request_key, payload_hash, status, expires_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, 'accepted', $5, $6, $6)
        ON CONFLICT (principal_key, action, request_key) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(principal_key)
    .bind(action)
    .bind(request_key)
    .bind(hash)
    .bind(now + Duration::hours(24))
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    if inserted.is_some() {
        return Ok(Claim::New);
    }

    let existing: Option<StoredRequest> = sqlx::query_as(
        r#"
        SELECT payload_hash, status, object_type, object_id, response_snapshot
        FROM sys_request
        WHERE principal_key = $1 AND action = $2 AND request_key = $3
        "#,
    )
    .bind(principal_key)
    .bind(action)
    .bind(request_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;

    let (stored_hash, status, object_type, object_id, response_snapshot) =
        existing.ok_or_else(|| ApiError::conflict("KEY_CONFLICT", "幂等凭据状态异常"))?;
    if stored_hash != hash {
        return Err(ApiError::key_conflict());
    }
    match status.as_str() {
        "done" => Ok(Claim::Replay {
            object_type,
            object_id,
            response_snapshot,
        }),
        "accepted" | "unknown" => Err(ApiError::conflict(
            "KEY_CONFLICT",
            "相同幂等键的请求正在处理或结果未知",
        )),
        "failed" => Err(ApiError::conflict(
            "KEY_CONFLICT",
            "相同幂等键的请求已失败，请使用新键重试",
        )),
        _ => Err(ApiError::conflict("KEY_CONFLICT", "幂等凭据状态未知")),
    }
}

/// 业务校验失败时登记失败状态（与失败尝试的副作用同提交，避免同键卡在 accepted）。
pub async fn mark_failed(
    tx: &mut Transaction<'_, Postgres>,
    principal_key: &str,
    action: &str,
    request_key: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    sqlx::query(
        r#"
        UPDATE sys_request
        SET status = 'failed', updated_at = $4, row_version = row_version + 1
        WHERE principal_key = $1 AND action = $2 AND request_key = $3 AND status = 'accepted'
        "#,
    )
    .bind(principal_key)
    .bind(action)
    .bind(request_key)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// 业务事务内完成幂等凭据，记录结果对象与首响应快照；与业务写入同提交。
/// `response_snapshot` 为 None 时保持旧对象安全视图回放（仅用于不重放令牌的认证类写操作）。
pub async fn complete(tx: &mut Transaction<'_, Postgres>, c: Completion<'_>) -> AppResult<()> {
    let affected = sqlx::query(
        r#"
        UPDATE sys_request
        SET status = 'done', object_type = $4, object_id = $5, response_snapshot = $6,
            updated_at = $7, row_version = row_version + 1
        WHERE principal_key = $1 AND action = $2 AND request_key = $3 AND status = 'accepted'
        "#,
    )
    .bind(c.principal_key)
    .bind(c.action)
    .bind(c.request_key)
    .bind(c.object_type)
    .bind(c.object_id)
    .bind(c.response_snapshot)
    .bind(c.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected();
    if affected != 1 {
        return Err(ApiError::internal("幂等凭据完成状态异常"));
    }
    Ok(())
}
