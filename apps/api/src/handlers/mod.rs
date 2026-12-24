pub mod auth;
pub mod b2;
pub mod iam;
pub mod public;
pub mod records;
pub mod settings;
pub mod sites;

use axum::http::HeaderMap;
use hope_core::{ApiError, AppResult, Principal, TargetObject};
use hope_db::audit::{self, AuditEvent};
use hope_db::idempotency::{self, Claim};
use serde::Serialize;
use serde_json::{Value, json};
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

/// 业务校验失败：登记幂等失败状态并提交已发生的失败副作用（如凭据尝试次数）。
pub async fn fail_write(
    state: &AppState,
    mut tx: Transaction<'_, Postgres>,
    principal: &Principal,
    action: &str,
    headers: &HeaderMap,
) {
    let Some(key) = header_str(headers, "Idempotency-Key") else {
        return;
    };
    let key = key.trim();
    if idempotency::mark_failed(
        &mut tx,
        &principal.principal_key(),
        action,
        key,
        state.now(),
    )
    .await
    .is_ok()
    {
        let _ = tx.commit().await;
    }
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

/// 读取新建对象的初始版本号，供单对象成功响应输出 ETag（B1-R07）。
/// 表名来自固定白名单，不接受外部输入。
pub async fn row_version_of(state: &AppState, table: &str, id: Uuid) -> i64 {
    let sql = match table {
        "org_dept" => "SELECT row_version FROM org_dept WHERE id = $1",
        "org_position" => "SELECT row_version FROM org_position WHERE id = $1",
        "org_head" => "SELECT row_version FROM org_head WHERE id = $1",
        "org_employee" => "SELECT row_version FROM org_employee WHERE id = $1",
        "org_assignment" => "SELECT row_version FROM org_assignment WHERE id = $1",
        "org_handover" => "SELECT row_version FROM org_handover WHERE id = $1",
        "iam_account" => "SELECT row_version FROM iam_account WHERE id = $1",
        "iam_role" => "SELECT row_version FROM iam_role WHERE id = $1",
        "iam_binding" => "SELECT row_version FROM iam_binding WHERE id = $1",
        "iam_rule" => "SELECT row_version FROM iam_rule WHERE id = $1",
        "cms_site" => "SELECT row_version FROM cms_site WHERE id = $1",
        "sys_entity" => "SELECT row_version FROM sys_entity WHERE id = $1",
        "sys_calendar" => "SELECT row_version FROM sys_calendar WHERE id = $1",
        "sys_setting" => "SELECT row_version FROM sys_setting WHERE id = $1",
        _ => return 1,
    };
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten()
        .unwrap_or(1)
}

/// 状态机/前置条件拒绝（409/412/422/428）写入拒绝审计（独立事务，不随业务回滚）。
pub async fn record_rejection(
    state: &AppState,
    request_id: &str,
    principal: &Principal,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    err: &ApiError,
) {
    if !matches!(err.status, 409 | 412 | 422 | 428) || err.code == "KEY_CONFLICT" {
        return;
    }
    let now = state.now();
    audit::record_denied(
        &state.pool,
        AuditEvent::allow(
            request_id,
            principal.account_id.to_string(),
            action,
            object_type,
            object_id,
            Some(json!({
                "allowed": false,
                "code": err.code,
                "status": err.status
            })),
            now,
        )
        .with_account(Some(principal.account_id))
        .with_reason(format!("{} {}", err.code, err.message))
        .with_origin("api")
        .with_scope(
            principal.site_id,
            principal.entity_id,
            principal.customer_id,
        ),
    )
    .await;
}

/// 服务调用失败时记录拒绝审计并转换为 API 错误。
/// B1-FE-01：先回滚业务事务释放行锁，再由独立连接写拒绝审计；避免持有
/// `iam_account` 等行锁时插入 `sys_audit`（外键 FOR KEY SHARE）造成自锁/连锁阻塞。
#[macro_export]
macro_rules! svc_try {
    ($state:expr, $tx:expr, $req_id:expr, $principal:expr, $action:expr, $otype:expr, $oid:expr, $expr:expr) => {{
        match $expr {
            Ok(v) => v,
            Err(e) => {
                let _ = $tx.rollback().await;
                $crate::handlers::record_rejection(
                    &$state,
                    &$req_id,
                    &$principal,
                    $action,
                    $otype,
                    $oid,
                    &e,
                )
                .await;
                return Err($crate::error::map_err(&$req_id, e));
            }
        }
    }};
}
