//! TBD-90 A（B4-A-18）私密文件下载补充守卫：
//! 被 `fin_*` 凭据列引用的文件，只有上传人本人或对至少一个引用业务行具有读权限的调用者可下载；
//! 未被 `fin_*` 引用的文件返回 `Ok(false)`，由原 `sys_file:content` 规则处理。

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal, Realm, evaluate};
use sqlx::PgPool;
use uuid::Uuid;

const FILE_HIDDEN: &str = "FILE_HIDDEN";

/// 查询引用该文件的全部 `fin_*` 业务行（物理表名, 行 ID）。
async fn referencing_rows(pool: &PgPool, file_id: Uuid) -> AppResult<Vec<(&'static str, Uuid)>> {
    let rows: Vec<(String, Uuid)> = sqlx::query_as(
        r#"
        SELECT res, rid FROM (
            SELECT 'fin_trigger'::text AS res, id AS rid FROM fin_trigger WHERE evidence_id = $1
            UNION ALL SELECT 'fin_usage', id FROM fin_usage WHERE proof_id = $1
            UNION ALL SELECT 'fin_adjustment', id FROM fin_adjustment WHERE evidence_id = $1
            UNION ALL SELECT 'fin_import', id FROM fin_import WHERE file_id = $1 OR errors_id = $1
            UNION ALL SELECT 'fin_receipt', id FROM fin_receipt WHERE proof_id = $1
            UNION ALL SELECT 'fin_claim', id FROM fin_claim WHERE proof_id = $1
            UNION ALL SELECT 'fin_refund', id FROM fin_refund WHERE proof_id = $1
            UNION ALL SELECT 'fin_refund_payment', id FROM fin_refund_payment WHERE proof_id = $1
            UNION ALL SELECT 'fin_invoice', id FROM fin_invoice WHERE file_id = $1
            UNION ALL SELECT 'fin_dispute', id FROM fin_dispute WHERE proof_id = $1
            UNION ALL SELECT 'fin_statement_action', id FROM fin_statement_action WHERE proof_id = $1
        ) x
        "#,
    )
    .bind(file_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(rows
        .into_iter()
        .filter_map(|(res, rid)| match res.as_str() {
            "fin_trigger" => Some(("fin_trigger", rid)),
            "fin_usage" => Some(("fin_usage", rid)),
            "fin_adjustment" => Some(("fin_adjustment", rid)),
            "fin_import" => Some(("fin_import", rid)),
            "fin_receipt" => Some(("fin_receipt", rid)),
            "fin_claim" => Some(("fin_claim", rid)),
            "fin_refund" => Some(("fin_refund", rid)),
            "fin_refund_payment" => Some(("fin_refund_payment", rid)),
            "fin_invoice" => Some(("fin_invoice", rid)),
            "fin_dispute" => Some(("fin_dispute", rid)),
            "fin_statement_action" => Some(("fin_statement_action", rid)),
            _ => None,
        })
        .collect())
}

/// 下载前守卫：
/// - `Ok(false)`：文件未被任何 `fin_*` 行引用，交由原有 `sys_file` 规则判定；
/// - `Ok(true)`：调用者为上传人或对引用行有读权限（非本人已写下载审计）；
/// - `Err(404 FILE_HIDDEN)`：文件被 `fin_*` 引用但调用者两者皆不满足。
pub async fn guard_fin_file_download(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    file_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let refs = referencing_rows(pool, file_id).await?;
    if refs.is_empty() {
        return Ok(false);
    }
    let owner: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT owner_id FROM sys_file WHERE id = $1")
            .bind(file_id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?;
    let Some(owner) = owner else {
        return Err(ApiError::new(404, FILE_HIDDEN, "文件不存在或无权访问"));
    };
    if owner == Some(principal.account_id) {
        return Ok(true);
    }
    if principal.realm != Realm::Staff {
        return Err(ApiError::new(404, FILE_HIDDEN, "文件不存在或无权访问"));
    }
    let rules = hope_iam::load_rules(pool, principal.account_id, principal.member_id, now).await?;
    for (res, rid) in &refs {
        let Ok(target) = hope_iam::load_target(pool, res, *rid, now).await else {
            continue;
        };
        if !hope_core::authz::isolation_ok(principal, &target) {
            continue;
        }
        if evaluate(principal, &rules, &target, res, "read", now).allowed {
            let event = hope_db::audit::AuditEvent::allow(
                req_id,
                principal.account_id.to_string(),
                "sys_file.download",
                "sys_file",
                Some(file_id),
                Some(serde_json::json!({ "via": res, "row_id": rid })),
                now,
            )
            .with_account(Some(principal.account_id))
            .with_origin("api")
            .with_scope(target.site_id, target.entity_id, target.customer_id);
            if let Err(err) = hope_db::audit::write_direct(pool, &event).await {
                tracing::error!(error = %err, "failed to write fin file download audit");
            }
            return Ok(true);
        }
    }
    Err(ApiError::new(404, FILE_HIDDEN, "文件不存在或无权访问"))
}
