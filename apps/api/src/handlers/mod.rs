pub mod ai;
pub mod auth;
pub mod b2;
pub mod b2_ops;
pub mod b3;
pub mod finance;
pub mod finance_s2;
pub mod finance_s3;
pub mod iam;
pub mod knowledge;
pub mod project;
pub mod public;
pub mod records;
pub mod settings;
pub mod sites;
pub mod ticket;
pub mod workflow;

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
            response_snapshot,
        } => {
            tx.rollback().await.map_err(ApiError::internal)?;
            let value = hope_db::replay::load_replay(
                &state.pool,
                object_type.as_deref(),
                object_id,
                response_snapshot.as_ref(),
            )
            .await?;
            Ok(WriteStart::Replay(value))
        }
    }
}

/// 旧版完成写事务（不记录响应快照）：仅用于认证令牌/上下文轮换等自定义重放语义的处理器。
pub async fn finish_write(
    state: &AppState,
    tx: Transaction<'_, Postgres>,
    principal: &Principal,
    action: &str,
    headers: &HeaderMap,
    object_type: &str,
    object_id: Uuid,
) -> AppResult<()> {
    finish_write_snapshot(
        state,
        tx,
        principal,
        action,
        headers,
        (object_type, object_id),
        None,
    )
    .await
}

/// 完成写事务并把首响应 data 快照与幂等凭据同事务落库（BE-B2-IDEM-REPLAY-01）。
/// 调用方须将 `response` 与最终返回给客户端的 `data` 保持同一对象，确保回放与首响应同形。
pub async fn finish_write_snapshot(
    state: &AppState,
    mut tx: Transaction<'_, Postgres>,
    principal: &Principal,
    action: &str,
    headers: &HeaderMap,
    target: (&str, Uuid),
    response: Option<&Value>,
) -> AppResult<()> {
    let key = header_str(headers, "Idempotency-Key")
        .ok_or_else(|| ApiError::bad_request("写操作必须携带 Idempotency-Key"))?
        .trim();
    idempotency::complete(
        &mut tx,
        idempotency::Completion {
            principal_key: &principal.principal_key(),
            action,
            request_key: key,
            object_type: target.0,
            object_id: target.1,
            response_snapshot: response,
            now: state.now(),
        },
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

fn row_version_sql(table: &str) -> Option<&'static str> {
    Some(match table {
        "wf_template" => "SELECT row_version FROM wf_template WHERE id = $1",
        "wf_version" => "SELECT row_version FROM wf_version WHERE id = $1",
        "wf_node" => "SELECT row_version FROM wf_node WHERE id = $1",
        "wf_edge" => "SELECT row_version FROM wf_edge WHERE id = $1",
        "wf_simulation" => "SELECT row_version FROM wf_simulation WHERE id = $1",
        "wf_instance" => "SELECT row_version FROM wf_instance WHERE id = $1",
        "wf_step" => "SELECT row_version FROM wf_step WHERE id = $1",
        "wf_delegation" => "SELECT row_version FROM wf_delegation WHERE id = $1",
        "wf_task" => "SELECT row_version FROM wf_task WHERE id = $1",
        "wf_action" => "SELECT row_version FROM wf_action WHERE id = $1",
        "wf_attachment" => "SELECT row_version FROM wf_attachment WHERE id = $1",
        "wf_cc" => "SELECT row_version FROM wf_cc WHERE id = $1",
        "wf_pause" => "SELECT row_version FROM wf_pause WHERE id = $1",
        "wf_execution" => "SELECT row_version FROM wf_execution WHERE id = $1",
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
        "ct_template" => "SELECT row_version FROM ct_template WHERE id = $1",
        "ct_contract" => "SELECT row_version FROM ct_contract WHERE id = $1",
        "ct_version" => "SELECT row_version FROM ct_version WHERE id = $1",
        "ct_line" => "SELECT row_version FROM ct_line WHERE id = $1",
        "ct_quote_use" => "SELECT row_version FROM ct_quote_use WHERE id = $1",
        "ct_party_sign" => "SELECT row_version FROM ct_party_sign WHERE id = $1",
        "ct_event" => "SELECT row_version FROM ct_event WHERE id = $1",
        "ct_change" => "SELECT row_version FROM ct_change WHERE id = $1",
        "ct_member" => "SELECT row_version FROM ct_member WHERE id = $1",
        "ct_disclosure" => "SELECT row_version FROM ct_disclosure WHERE id = $1",
        "ct_delivery_job" => "SELECT row_version FROM ct_delivery_job WHERE id = $1",
        "ct_effect_basis" => "SELECT row_version FROM ct_effect_basis WHERE id = $1",
        "pm_project" => "SELECT row_version FROM pm_project WHERE id = $1",
        "pm_scope" => "SELECT row_version FROM pm_scope WHERE id = $1",
        "pm_member" => "SELECT row_version FROM pm_member WHERE id = $1",
        "pm_template" => "SELECT row_version FROM pm_template WHERE id = $1",
        "pm_milestone" => "SELECT row_version FROM pm_milestone WHERE id = $1",
        "pm_requirement" => "SELECT row_version FROM pm_requirement WHERE id = $1",
        "pm_task" => "SELECT row_version FROM pm_task WHERE id = $1",
        "pm_dependency" => "SELECT row_version FROM pm_dependency WHERE id = $1",
        "pm_worklog" => "SELECT row_version FROM pm_worklog WHERE id = $1",
        "pm_risk" => "SELECT row_version FROM pm_risk WHERE id = $1",
        "pm_change" => "SELECT row_version FROM pm_change WHERE id = $1",
        "pm_defect" => "SELECT row_version FROM pm_defect WHERE id = $1",
        "pm_deployment" => "SELECT row_version FROM pm_deployment WHERE id = $1",
        "pm_delivery" => "SELECT row_version FROM pm_delivery WHERE id = $1",
        "pm_acceptance" => "SELECT row_version FROM pm_acceptance WHERE id = $1",
        "pm_handover" => "SELECT row_version FROM pm_handover WHERE id = $1",
        "pm_event" => "SELECT row_version FROM pm_event WHERE id = $1",
        "pm_accept_item" => "SELECT row_version FROM pm_accept_item WHERE id = $1",
        "svc_group" => "SELECT row_version FROM svc_group WHERE id = $1",
        "svc_shift" => "SELECT row_version FROM svc_shift WHERE id = $1",
        "svc_category" => "SELECT row_version FROM svc_category WHERE id = $1",
        "svc_incident" => "SELECT row_version FROM svc_incident WHERE id = $1",
        "svc_ticket" => "SELECT row_version FROM svc_ticket WHERE id = $1",
        "svc_scope" => "SELECT row_version FROM svc_scope WHERE id = $1",
        "svc_link" => "SELECT row_version FROM svc_link WHERE id = $1",
        "svc_assignment" => "SELECT row_version FROM svc_assignment WHERE id = $1",
        "svc_message" => "SELECT row_version FROM svc_message WHERE id = $1",
        "svc_attachment" => "SELECT row_version FROM svc_attachment WHERE id = $1",
        "svc_transition" => "SELECT row_version FROM svc_transition WHERE id = $1",
        "svc_sla_rule" => "SELECT row_version FROM svc_sla_rule WHERE id = $1",
        "svc_clock" => "SELECT row_version FROM svc_clock WHERE id = $1",
        "svc_pause" => "SELECT row_version FROM svc_pause WHERE id = $1",
        "svc_worklog" => "SELECT row_version FROM svc_worklog WHERE id = $1",
        "svc_remote" => "SELECT row_version FROM svc_remote WHERE id = $1",
        "svc_charge" => "SELECT row_version FROM svc_charge WHERE id = $1",
        "svc_solution" => "SELECT row_version FROM svc_solution WHERE id = $1",
        "svc_rating" => "SELECT row_version FROM svc_rating WHERE id = $1",
        "fin_period" => "SELECT row_version FROM fin_period WHERE id = $1",
        "fin_plan" => "SELECT row_version FROM fin_plan WHERE id = $1",
        "fin_trigger" => "SELECT row_version FROM fin_trigger WHERE id = $1",
        "fin_usage" => "SELECT row_version FROM fin_usage WHERE id = $1",
        "fin_receivable" => "SELECT row_version FROM fin_receivable WHERE id = $1",
        "fin_ar_line" => "SELECT row_version FROM fin_ar_line WHERE id = $1",
        "fin_adjustment" => "SELECT row_version FROM fin_adjustment WHERE id = $1",
        "fin_dunning" => "SELECT row_version FROM fin_dunning WHERE id = $1",
        "fin_bank_account" => "SELECT row_version FROM fin_bank_account WHERE id = $1",
        "fin_import" => "SELECT row_version FROM fin_import WHERE id = $1",
        "fin_receipt" => "SELECT row_version FROM fin_receipt WHERE id = $1",
        "fin_claim" => "SELECT row_version FROM fin_claim WHERE id = $1",
        "fin_allocation" => "SELECT row_version FROM fin_allocation WHERE id = $1",
        "fin_allocation_line" => "SELECT row_version FROM fin_allocation_line WHERE id = $1",
        "fin_account_profile" => "SELECT row_version FROM fin_account_profile WHERE id = $1",
        "fin_statement" => "SELECT row_version FROM fin_statement WHERE id = $1",
        "fin_statement_line" => "SELECT row_version FROM fin_statement_line WHERE id = $1",
        "fin_dispute" => "SELECT row_version FROM fin_dispute WHERE id = $1",
        "fin_statement_action" => "SELECT row_version FROM fin_statement_action WHERE id = $1",
        _ => return None,
    })
}

/// 读取新建对象的初始版本号，供单对象成功响应输出 ETag（B1-R07）。
/// 表名来自固定白名单，不接受外部输入。
pub async fn row_version_of(state: &AppState, table: &str, id: Uuid) -> i64 {
    let Some(sql) = row_version_sql(table) else {
        return 1;
    };
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten()
        .unwrap_or(1)
}

/// 事务内读取行版本：新建行尚未提交时也能写入幂等响应快照，避免首响应与重放版本不一致。
pub async fn row_version_tx(tx: &mut Transaction<'_, Postgres>, table: &str, id: Uuid) -> i64 {
    let Some(sql) = row_version_sql(table) else {
        return 1;
    };
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&mut **tx)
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
