pub mod auth;
pub mod iam;
pub mod records;
pub mod settings;
pub mod sites;

use axum::http::HeaderMap;
use hope_core::{ApiError, AppResult, Principal, TargetObject};
use hope_db::idempotency::{self, Claim};
use serde::Serialize;
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::error::{ApiErr, ApiResult};
use crate::extract::header_str;
use crate::state::AppState;

pub enum WriteStart {
    Tx(Transaction<'static, Postgres>),
    Replay(Value),
}

/// 开始写事务：校验并登记幂等键；重复提交返回原结果快照。
pub async fn start_write<T: Serialize>(
    state: &AppState,
    principal: &Principal,
    action: &str,
    headers: &HeaderMap,
    payload: &T,
) -> AppResult<WriteStart> {
    let key = header_str(headers, "Idempotency-Key")
        .ok_or_else(|| ApiError::bad_request("写操作必须携带 Idempotency-Key"))?
        .trim()
        .to_string();
    let hash = idempotency::payload_hash(payload)?;
    let now = state.now();
    let mut tx = state.pool.begin().await.map_err(ApiError::internal)?;
    match idempotency::claim(
        &mut tx,
        &principal.principal_key(),
        action,
        &key,
        &hash,
        now,
    )
    .await?
    {
        Claim::New => Ok(WriteStart::Tx(tx)),
        Claim::Replay {
            object_type,
            object_id,
        } => {
            tx.rollback().await.map_err(ApiError::internal)?;
            let value =
                hope_db::replay::load_replay(&state.pool, object_type.as_deref(), object_id)
                    .await?;
            Ok(WriteStart::Replay(value))
        }
    }
}

pub async fn finish_write(
    state: &AppState,
    mut tx: Transaction<'_, Postgres>,
    principal: &Principal,
    action: &str,
    headers: &HeaderMap,
    object_type: &str,
    object_id: Uuid,
) -> AppResult<()> {
    let key = header_str(headers, "Idempotency-Key")
        .ok_or_else(|| ApiError::bad_request("写操作必须携带 Idempotency-Key"))?
        .trim();
    idempotency::complete(
        &mut tx,
        &principal.principal_key(),
        action,
        key,
        object_type,
        object_id,
        state.now(),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(())
}

pub async fn authorize_target(
    state: &AppState,
    request_id: &str,
    principal: &Principal,
    target: &TargetObject,
    resource: &str,
    action: &str,
) -> ApiResult<()> {
    let now = state.now();
    hope_iam::authorize_or_deny(
        &state.pool,
        request_id,
        principal,
        target,
        resource,
        action,
        now,
    )
    .await
    .map(|_| ())
    .map_err(|e| ApiErr::new(request_id, e))
}

pub async fn authorize_existing(
    state: &AppState,
    request_id: &str,
    principal: &Principal,
    resource: &str,
    id: Uuid,
    action: &str,
) -> ApiResult<TargetObject> {
    let now = state.now();
    let target = hope_iam::load_target(&state.pool, resource, id, now)
        .await
        .map_err(|e| ApiErr::new(request_id, e))?;
    authorize_target(state, request_id, principal, &target, resource, action).await?;
    Ok(target)
}

pub fn if_match(headers: &HeaderMap) -> Option<&str> {
    header_str(headers, "If-Match")
}
