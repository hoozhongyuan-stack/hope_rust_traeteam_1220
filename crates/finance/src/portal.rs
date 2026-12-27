//! B4 S2 客户门户财务准入（TBD-88 A）与客户已交付发票列表（API-06-020）。

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Effect, Page, Principal, Realm};
use hope_iam::load_rules;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PortalMember {
    pub account_id: Uuid,
    pub member_id: Uuid,
    pub customer_id: Uuid,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalAction {
    ApplyInvoice,
    QueryInvoices,
    QueryStatements,
    ReadStatement,
    CreateDispute,
    ConfirmStatement,
}

fn portal_rule_action(action: PortalAction) -> (&'static str, &'static str) {
    match action {
        PortalAction::ApplyInvoice => ("fin_bill_request", "portal_create"),
        PortalAction::QueryInvoices => ("fin_invoice", "portal_list"),
        PortalAction::QueryStatements => ("fin_statement", "portal_list"),
        PortalAction::ReadStatement => ("fin_statement", "portal_read"),
        PortalAction::CreateDispute => ("fin_dispute", "portal_create"),
        PortalAction::ConfirmStatement => ("fin_statement", "portal_confirm"),
    }
}

fn rule_covers(
    rule: &hope_core::EffectiveRule,
    customer_id: Uuid,
    entity_id: Option<Uuid>,
) -> bool {
    if !rule.scope_spec.customer_ids.is_empty()
        && !rule.scope_spec.customer_ids.contains(&customer_id)
    {
        return false;
    }
    if let Some(entity) = entity_id
        && !rule.scope_spec.entity_ids.is_empty()
        && !rule.scope_spec.entity_ids.contains(&entity)
    {
        return false;
    }
    true
}

/// 客户门户财务接口四层准入：客户会话 + 有效成员/站点授权 + 站点门户开放 + 客户可用 +
/// 动作准入（`member_role='admin'` 或显式 `iam_rule` 允许）。
pub async fn authorize_portal_fin(
    pool: &PgPool,
    principal: &Principal,
    action: PortalAction,
    target_entity: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<PortalMember> {
    if !matches!(principal.realm, Realm::Customer) {
        return Err(ApiError::forbidden("客户会话专属接口"));
    }
    let Some(customer_id) = principal.customer_id else {
        return Err(ApiError::forbidden("当前账号未绑定客户企业"));
    };
    let member_row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, member_role FROM iam_member WHERE account_id = $1 AND customer_id = $2 AND state = 'active' AND (ends_at IS NULL OR ends_at > $3)",
    )
    .bind(principal.account_id)
    .bind(customer_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((member_id, member_role)) = member_row else {
        return Err(ApiError::forbidden("客户成员无效或已过期"));
    };
    if let Some(site_id) = principal.site_id {
        let site_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM iam_member_site WHERE member_id = $1 AND site_id = $2 AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3))",
        )
        .bind(member_id)
        .bind(site_id)
        .bind(now)
        .fetch_one(pool)
        .await
        .map_err(ApiError::internal)?;
        if !site_ok {
            return Err(ApiError::forbidden("当前站点未授权该客户成员"));
        }
        let site: Option<(String, Option<DateTime<Utc>>, Value)> =
            sqlx::query_as("SELECT status, deleted_at, portal_policy FROM cms_site WHERE id = $1")
                .bind(site_id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?;
        let Some((status, deleted_at, policy)) = site else {
            return Err(ApiError::forbidden("站点不可用"));
        };
        let disabled = deleted_at.is_some() || matches!(status.as_str(), "disabled" | "recycled");
        let portal_off = policy
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|v| !v);
        if disabled || portal_off {
            return Err(ApiError::forbidden("当前站点未开放客户门户"));
        }
    }
    let customer: Option<(String, Option<DateTime<Utc>>, String)> =
        sqlx::query_as("SELECT lifecycle, deleted_at, cooperation FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?;
    let Some((lifecycle, deleted_at, cooperation)) = customer else {
        return Err(ApiError::forbidden("客户企业不可用"));
    };
    if deleted_at.is_some() || lifecycle == "disabled" || cooperation == "ended" {
        return Err(ApiError::forbidden("客户企业已停用"));
    }

    let is_admin = member_role == "admin";
    if !is_admin {
        let (resource, act) = portal_rule_action(action);
        let rules = load_rules(pool, principal.account_id, Some(member_id), now).await?;
        let mut allowed = false;
        let mut denied = false;
        for rule in &rules {
            if rule.starts_at > now || rule.ends_at.is_some_and(|e| e <= now) {
                continue;
            }
            let res_match = rule.resource == "*" || rule.resource == resource;
            let act_match = rule.action == "*" || rule.action == act;
            if !res_match || !act_match || !rule_covers(rule, customer_id, target_entity) {
                continue;
            }
            match rule.effect {
                Effect::Allow => allowed = true,
                Effect::Deny => denied = true,
            }
        }
        if !allowed || denied {
            return Err(ApiError::forbidden("未授予该客户财务权限"));
        }
    }
    Ok(PortalMember {
        account_id: principal.account_id,
        member_id,
        customer_id,
        is_admin,
    })
}

/// 客户法人级显式门户规则（仅 scope_spec.customer_ids 明确包含当前客户时生效）。
pub async fn has_customer_level_portal_rule(
    pool: &PgPool,
    account_id: Uuid,
    member_id: Uuid,
    resource: &str,
    action: &str,
    customer_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules = load_rules(pool, account_id, Some(member_id), now).await?;
    let mut allowed = false;
    let mut denied = false;
    for rule in &rules {
        if rule.starts_at > now || rule.ends_at.is_some_and(|e| e <= now) {
            continue;
        }
        if rule.resource != "*" && rule.resource != resource {
            continue;
        }
        if rule.action != "*" && rule.action != action {
            continue;
        }
        if rule.scope_spec.customer_ids.is_empty()
            || !rule.scope_spec.customer_ids.contains(&customer_id)
        {
            continue;
        }
        match rule.effect {
            Effect::Allow => allowed = true,
            Effect::Deny => denied = true,
        }
    }
    Ok(allowed && !denied)
}

/// 账单对象可见性（§11.5.3）：合同账单须有效披露含 amount/payment_nodes；
/// 跨合同汇总账单仅 admin 或显式客户法人级 portal_read 可见。
pub async fn statement_visible(
    pool: &PgPool,
    member: &PortalMember,
    contract_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    match contract_id {
        Some(cid) => has_contract_disclosure_pool(pool, member.member_id, cid, now).await,
        None => {
            if member.is_admin {
                return Ok(true);
            }
            has_customer_level_portal_rule(
                pool,
                member.account_id,
                member.member_id,
                "fin_statement",
                "portal_read",
                member.customer_id,
                now,
            )
            .await
        }
    }
}

fn has_scope_amount(scope: &Value) -> bool {
    scope.as_array().is_some_and(|arr| {
        arr.iter()
            .any(|v| matches!(v.as_str(), Some("amount" | "payment_nodes")))
    })
}

pub async fn has_contract_disclosure_pool(
    pool: &PgPool,
    member_id: Uuid,
    contract_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let scope: Option<Value> = sqlx::query_scalar(
        r#"
        SELECT d.scope
        FROM ct_disclosure d
        JOIN ct_version v ON v.id = d.version_id
        JOIN ct_contract c ON c.id = v.contract_id
        WHERE c.id = $1 AND d.member_id = $2 AND d.revoked_at IS NULL AND d.granted_at <= $3
        ORDER BY d.granted_at DESC LIMIT 1
        "#,
    )
    .bind(contract_id)
    .bind(member_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(scope.is_some_and(|s| has_scope_amount(&s)))
}

/// API-06-020 客户查询发票：仅返回当前企业已交付且非作废的正票与关联红票，
/// 逐单校验合同归属与金额披露范围；SQL 层过滤避免泄露他客户行数与字段。
pub async fn portal_invoices(
    pool: &PgPool,
    principal: &Principal,
    member: &PortalMember,
    contract_id: Option<Uuid>,
    cursor: Option<&str>,
    limit: Option<i64>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    if !matches!(principal.realm, Realm::Customer) {
        return Err(ApiError::forbidden("客户会话专属接口"));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(422, "06_020_FILTER", "limit 需在 1..=100"));
    }
    let offset: i64 = match cursor {
        Some(c) if !c.trim().is_empty() => {
            let trimmed = c.trim();
            if trimmed.len() > 512 {
                return Err(ApiError::new(400, "06_020_CURSOR", "游标失效"));
            }
            trimmed
                .strip_prefix("o:")
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|v| *v >= 0)
                .ok_or_else(|| ApiError::new(400, "06_020_CURSOR", "游标失效"))?
        }
        _ => 0,
    };
    if let Some(cid) = contract_id {
        let owned: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ct_contract WHERE id = $1 AND customer_id = $2)",
        )
        .bind(cid)
        .bind(member.customer_id)
        .fetch_one(pool)
        .await
        .map_err(ApiError::internal)?;
        if !owned || !has_contract_disclosure_pool(pool, member.member_id, cid, now).await? {
            return Err(ApiError::new(422, "06_020_BUYER", "非当前购方"));
        }
    }
    let total: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM fin_invoice t
        JOIN fin_bill_request b ON b.id = t.request_id
        JOIN LATERAL (
            SELECT c.id, c.customer_id
            FROM fin_bill_item bi
            JOIN ct_line l ON l.id = bi.line_id
            JOIN ct_version v ON v.id = l.version_id
            JOIN ct_contract c ON c.id = v.contract_id
            WHERE bi.request_id = b.id
            ORDER BY bi.created_at, bi.id
            LIMIT 1
        ) c ON TRUE
        WHERE b.customer_id = $1
          AND c.customer_id = $1
          AND t.status <> 'void'
          AND (b.status = 'delivered' OR t.delivered_at IS NOT NULL)
          AND ($2::uuid IS NULL OR c.id = $2)
          AND EXISTS (
              SELECT 1 FROM ct_disclosure d
              JOIN ct_version dv ON dv.id = d.version_id
              WHERE dv.contract_id = c.id
                AND d.member_id = $3
                AND d.revoked_at IS NULL
                AND d.granted_at <= $4
                AND (d.scope ? 'amount' OR d.scope ? 'payment_nodes')
          )
        "#,
    )
    .bind(member.customer_id)
    .bind(contract_id)
    .bind(member.member_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    let rows = sqlx::query(
        r#"
        SELECT t.id, t.invoice_no, t.gross::text AS gross, t.status, t.file_id, t.updated_at
        FROM fin_invoice t
        JOIN fin_bill_request b ON b.id = t.request_id
        JOIN LATERAL (
            SELECT c.id, c.customer_id
            FROM fin_bill_item bi
            JOIN ct_line l ON l.id = bi.line_id
            JOIN ct_version v ON v.id = l.version_id
            JOIN ct_contract c ON c.id = v.contract_id
            WHERE bi.request_id = b.id
            ORDER BY bi.created_at, bi.id
            LIMIT 1
        ) c ON TRUE
        WHERE b.customer_id = $1
          AND c.customer_id = $1
          AND t.status <> 'void'
          AND (b.status = 'delivered' OR t.delivered_at IS NOT NULL)
          AND ($2::uuid IS NULL OR c.id = $2)
          AND EXISTS (
              SELECT 1 FROM ct_disclosure d
              JOIN ct_version dv ON dv.id = d.version_id
              WHERE dv.contract_id = c.id
                AND d.member_id = $3
                AND d.revoked_at IS NULL
                AND d.granted_at <= $4
                AND (d.scope ? 'amount' OR d.scope ? 'payment_nodes')
          )
        ORDER BY COALESCE(t.original_id, t.id), t.updated_at DESC, t.id DESC
        LIMIT $5 OFFSET $6
        "#,
    )
    .bind(member.customer_id)
    .bind(contract_id)
    .bind(member.member_id)
    .bind(now)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            let id: Uuid = row.get("id");
            let invoice_no: String = row.get("invoice_no");
            let gross: String = row.get("gross");
            let status: String = row.get("status");
            let file_id: Option<Uuid> = row.get("file_id");
            json!({
                "id": id,
                "invoice_no": invoice_no,
                "gross": gross,
                "status": status,
                "file_id": file_id,
                "binding_id": Value::Null
            })
        })
        .collect();
    let has_more = offset + limit < total;
    let next_cursor = has_more.then(|| format!("o:{}", offset + limit));
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}
