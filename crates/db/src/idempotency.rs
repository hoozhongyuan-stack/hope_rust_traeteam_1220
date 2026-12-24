use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    New,
    Replay {
        object_type: Option<String>,
        object_id: Option<Uuid>,
    },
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

    let existing: Option<(String, String, Option<String>, Option<Uuid>)> = sqlx::query_as(
        r#"
        SELECT payload_hash, status, object_type, object_id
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

    let (stored_hash, status, object_type, object_id) =
        existing.ok_or_else(|| ApiError::conflict("KEY_CONFLICT", "幂等凭据状态异常"))?;
    if stored_hash != hash {
        return Err(ApiError::key_conflict());
    }
    match status.as_str() {
        "done" => Ok(Claim::Replay {
            object_type,
            object_id,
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

/// 业务事务内完成幂等凭据，记录结果对象；与业务写入同提交。
pub async fn complete(
    tx: &mut Transaction<'_, Postgres>,
    principal_key: &str,
    action: &str,
    request_key: &str,
    object_type: &str,
    object_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let affected = sqlx::query(
        r#"
        UPDATE sys_request
        SET status = 'done', object_type = $4, object_id = $5, updated_at = $6, row_version = row_version + 1
        WHERE principal_key = $1 AND action = $2 AND request_key = $3 AND status = 'accepted'
        "#,
    )
    .bind(principal_key)
    .bind(action)
    .bind(request_key)
    .bind(object_type)
    .bind(object_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .rows_affected();
    if affected != 1 {
        return Err(ApiError::internal("幂等凭据完成状态异常"));
    }
    Ok(())
}
