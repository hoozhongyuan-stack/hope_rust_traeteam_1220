//! 模块 04 客户中心门户（UI-04-09/10/11）：
//! 服务端复核客户身份域、企业成员与站点准入、项目成员披露 scope（pm_member.rights）
//! 与逐单授权；客户在线验收逐项确认，退回生成整改任务；逾期不自动通过；
//! 线下凭据须双人复核（缺复核或越权一律拒绝）。

use bigdecimal::BigDecimal;
use chrono::{DateTime, NaiveDate, Utc};
use hope_core::{ApiError, AppResult, Page, Principal, Realm};
use hope_iam::{WriteCtx, check_if_match};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::models::{ChangeDecision, DecideAcceptance};
use crate::service::{
    due_or_fallback_due, load_project_plain, on_acceptance_passed, verifier_eligible,
    write_audit_redacted, write_pm_event,
};
use crate::today_beijing;

fn require_customer(principal: &Principal, code: &str, status: u16) -> AppResult<(Uuid, Uuid)> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(status, code, "仅客户成员可访问"));
    }
    let customer_id = principal
        .customer_id
        .ok_or_else(|| ApiError::new(status, code, "企业授权无效"))?;
    let member_id = principal
        .member_id
        .ok_or_else(|| ApiError::new(status, code, "企业成员授权无效"))?;
    Ok((customer_id, member_id))
}

async fn member_site_ok(
    pool: &PgPool,
    member_id: Uuid,
    site_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM iam_member WHERE id = $1")
        .bind(member_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?;
    if state.as_deref() != Some("active") {
        return Ok(false);
    }
    let Some(site_id) = site_id else {
        return Ok(true);
    };
    let ok: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_member_site
            WHERE member_id = $1 AND site_id = $2
              AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        )
        "#,
    )
    .bind(member_id)
    .bind(site_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(ok)
}

async fn member_site_ok_tx(
    tx: &mut Transaction<'_, Postgres>,
    member_id: Uuid,
    site_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM iam_member WHERE id = $1")
        .bind(member_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if state.as_deref() != Some("active") {
        return Ok(false);
    }
    let Some(site_id) = site_id else {
        return Ok(true);
    };
    let ok: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_member_site
            WHERE member_id = $1 AND site_id = $2
              AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        )
        "#,
    )
    .bind(member_id)
    .bind(site_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(ok)
}

/// 披露 scope 解析：支持数组 `["progress", ...]`、对象 `{"scopes":[...]}`、
/// 对象布尔键 `{"acceptance": true}` 与 `{"scope":"progress"}`；`*`/`all` 视为全部。
pub fn scope_permits(rights: &Value, key: &str) -> bool {
    fn list_has(list: &[Value], key: &str) -> bool {
        list.iter().any(|v| {
            v.as_str()
                .is_some_and(|s| s == key || s == "*" || s == "all")
        })
    }
    if let Some(arr) = rights.as_array() {
        return list_has(arr, key);
    }
    if let Some(obj) = rights.as_object() {
        if let Some(scopes) = obj.get("scopes").and_then(Value::as_array) {
            return list_has(scopes, key);
        }
        if let Some(boolean) = obj.get(key).and_then(Value::as_bool) {
            return boolean;
        }
        if let Some(scope) = obj.get("scope").and_then(Value::as_str) {
            return scope == key || scope == "*" || scope == "all";
        }
    }
    false
}

fn parse_cursor(raw: &str) -> Option<(DateTime<Utc>, Uuid)> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() != 3 || parts[0] != "c" {
        return None;
    }
    let micros: i64 = parts[1].parse().ok()?;
    let ts = DateTime::from_timestamp_micros(micros)?;
    let id = Uuid::parse_str(parts[2]).ok()?;
    Some((ts, id))
}

/// API-04-012 查询对客项目（仅返回授权项目，屏蔽内部风险与工时）。
pub async fn portal_list(
    pool: &PgPool,
    principal: &Principal,
    cursor: Option<&str>,
    limit: Option<i64>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    let (customer_id, member_id) = require_customer(principal, "04_012_PROJECT_ACCESS", 409)?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(
            409,
            "04_012_PROJECT_ACCESS",
            "项目访问未开放",
        ));
    }
    let limit = limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(422, "04_012_FILTER", "limit 需在 1..=100"));
    }
    // 受限账号按批次扫描，遇无 progress 披露项跳过并继续补齐，避免前 limit+1 条不可见时提前截断。
    let batch = (limit + 1).max(50);
    let mut scan_cursor: Option<(DateTime<Utc>, Uuid)> = None;
    if let Some(raw) = cursor.filter(|s| !s.trim().is_empty()) {
        let Some((ts, cid)) = parse_cursor(raw) else {
            return Err(ApiError::new(400, "04_012_CURSOR", "游标失效"));
        };
        scan_cursor = Some((ts, cid));
    }
    let mut items = Vec::new();
    let mut next_key: Option<(DateTime<Utc>, Uuid)> = None;
    let mut has_more = false;
    loop {
        let rows = if let Some((ts, cid)) = scan_cursor {
            sqlx::query(
                r#"
                SELECT p.id, p.name, p.status, p.updated_at, pm.rights
                FROM pm_project p
                JOIN pm_member pm ON pm.project_id = p.id
                WHERE p.customer_id = $1 AND pm.member_id = $2
                  AND pm.starts_at <= $3 AND (pm.ends_at IS NULL OR pm.ends_at > $3)
                  AND p.status NOT IN ('draft', 'ended')
                  AND (p.updated_at, p.id) < ($4, $5)
                ORDER BY p.updated_at DESC, p.id DESC LIMIT $6
                "#,
            )
            .bind(customer_id)
            .bind(member_id)
            .bind(now)
            .bind(ts)
            .bind(cid)
            .bind(batch)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?
        } else {
            sqlx::query(
                r#"
                SELECT p.id, p.name, p.status, p.updated_at, pm.rights
                FROM pm_project p
                JOIN pm_member pm ON pm.project_id = p.id
                WHERE p.customer_id = $1 AND pm.member_id = $2
                  AND pm.starts_at <= $3 AND (pm.ends_at IS NULL OR pm.ends_at > $3)
                  AND p.status NOT IN ('draft', 'ended')
                ORDER BY p.updated_at DESC, p.id DESC LIMIT $4
                "#,
            )
            .bind(customer_id)
            .bind(member_id)
            .bind(now)
            .bind(batch)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?
        };
        if rows.is_empty() {
            break;
        }
        let fetched = rows.len();
        let mut last_row_key: Option<(DateTime<Utc>, Uuid)> = None;
        for row in rows {
            let id: Uuid = row.try_get("id").map_err(ApiError::internal)?;
            let rights: Value = row.try_get("rights").map_err(ApiError::internal)?;
            let updated_at: DateTime<Utc> =
                row.try_get("updated_at").map_err(ApiError::internal)?;
            last_row_key = Some((updated_at, id));
            if !scope_permits(&rights, "progress") {
                continue;
            }
            if items.len() as i64 >= limit {
                has_more = true;
                break;
            }
            let name: String = row.try_get("name").map_err(ApiError::internal)?;
            let status: String = row.try_get("status").map_err(ApiError::internal)?;
            next_key = Some((updated_at, id));
            items.push(json!({"id": id, "name": name, "status": status}));
        }
        if has_more || fetched < batch as usize {
            break;
        }
        scan_cursor = last_row_key;
    }
    let next_cursor = if has_more {
        next_key.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
    } else {
        None
    };
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

/// API-04-013 查阅项目进展（按成员披露范围过滤公开资料，屏蔽内部工时与成本）。
pub async fn portal_project(
    pool: &PgPool,
    principal: &Principal,
    project_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let (customer_id, member_id) = require_customer(principal, "04_013_PROJECT", 422)?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(422, "04_013_PROJECT", "项目不可查"));
    }
    let project = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT customer_id, status FROM pm_project WHERE id = $1",
    )
    .bind(project_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((p_customer, status)) = project else {
        return Err(ApiError::new(422, "04_013_PROJECT", "项目不可查"));
    };
    if p_customer != customer_id || matches!(status.as_str(), "draft" | "ended") {
        return Err(ApiError::new(422, "04_013_PROJECT", "项目不可查"));
    }
    let rights: Option<Value> = sqlx::query_scalar(
        r#"
        SELECT rights FROM pm_member
        WHERE project_id = $1 AND member_id = $2
          AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(project_id)
    .bind(member_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(rights) = rights else {
        return Err(ApiError::new(422, "04_013_PROJECT", "项目不可查"));
    };
    let milestones: Vec<Value> = if scope_permits(&rights, "progress") {
        let rows: Vec<(String, NaiveDate, String)> = sqlx::query_as(
            "SELECT title, due_on, result FROM pm_milestone WHERE project_id = $1 AND result <> 'cancelled' ORDER BY baseline_on, code",
        )
        .bind(project_id)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?;
        rows.into_iter()
            .map(|(title, due, result)| {
                json!({"name": title, "due_on": due.to_string(), "status": result})
            })
            .collect()
    } else {
        Vec::new()
    };
    let deliveries: Vec<Value> = if scope_permits(&rights, "deliveries") {
        let rows: Vec<(Uuid, String, i32)> = sqlx::query_as(
            "SELECT id, code, revision FROM pm_delivery WHERE project_id = $1 AND visible = true ORDER BY code, revision",
        )
        .bind(project_id)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?;
        rows.into_iter()
            .map(|(id, code, revision)| json!({"id": id, "name": code, "revision": revision}))
            .collect()
    } else {
        Vec::new()
    };
    let acceptance_ids: Vec<Uuid> = if scope_permits(&rights, "acceptance") {
        sqlx::query_scalar(
            "SELECT id FROM pm_acceptance WHERE project_id = $1 AND conclusion = 'pending' ORDER BY requested_at DESC, id DESC",
        )
        .bind(project_id)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?
    } else {
        Vec::new()
    };
    Ok(json!({
        "milestones": milestones,
        "deliveries": deliveries,
        "acceptance_ids": acceptance_ids
    }))
}

/// API-04-017 读取待验收版本（核准项目授权范围，返回该轮次 ETag；过期不代替客户通过）。
pub async fn portal_acceptance_view(
    pool: &PgPool,
    principal: &Principal,
    acceptance_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let (customer_id, member_id) = require_customer(principal, "04_017_ROUND", 422)?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    }
    let row = sqlx::query_as::<_, (Uuid, Uuid, i32, NaiveDate, String, Option<Uuid>, i64, Uuid, String)>(
        r#"
        SELECT a.id, a.project_id, a.round_no, a.due_on, a.conclusion, a.reviewer_id, a.row_version, p.customer_id, p.status
        FROM pm_acceptance a JOIN pm_project p ON p.id = a.project_id
        WHERE a.id = $1
        "#,
    )
    .bind(acceptance_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((
        id,
        project_id,
        round_no,
        due_on,
        conclusion,
        reviewer_id,
        row_version,
        p_customer,
        project_status,
    )) = row
    else {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    };
    if p_customer != customer_id {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    }
    if project_status == "ended" {
        return Err(ApiError::new(
            422,
            "04_017_ROUND",
            "项目已终止，验收轮次不可见",
        ));
    }
    if project_status == "draft" {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    }
    let rights: Option<Value> = sqlx::query_scalar(
        r#"
        SELECT rights FROM pm_member
        WHERE project_id = $1 AND member_id = $2
          AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(project_id)
    .bind(member_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(rights) = rights else {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    };
    // 披露 scope 始终校验；reviewer_id 仅作为附加的指定验收人限制，命中不得跳过撤权/未披露。
    if !scope_permits(&rights, "acceptance") {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    }
    if let Some(r) = reviewer_id
        && r != member_id
    {
        return Err(ApiError::new(422, "04_017_ROUND", "轮次不可见"));
    }
    let items: Vec<(Uuid, String)> = sqlx::query_as(
        r#"
        SELECT i.delivery_id, d.code
        FROM pm_accept_item i JOIN pm_delivery d ON d.id = i.delivery_id
        WHERE i.acceptance_id = $1 ORDER BY i.created_at, i.id
        "#,
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(json!({
        "id": id,
        "round_no": round_no,
        "due_on": due_on.to_string(),
        "items": items.into_iter().map(|(delivery_id, title)| json!({"delivery_id": delivery_id, "title": title})).collect::<Vec<_>>(),
        "conclusion": conclusion,
        "row_version": row_version
    }))
}

/// API-04-018 读取客户变更版本（仅展示已送达客户的范围与本次报价，不公开内部估算）。
pub async fn portal_change_view(
    pool: &PgPool,
    principal: &Principal,
    change_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let (customer_id, member_id) = require_customer(principal, "04_018_DISCLOSURE", 409)?;
    if !member_site_ok(pool, member_id, principal.site_id, now).await? {
        return Err(ApiError::new(409, "04_018_DISCLOSURE", "未开放"));
    }
    let row = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            String,
            String,
            Value,
            Value,
            Uuid,
            i64,
            NaiveDate,
        ),
    >(
        r#"
        SELECT c.id, c.project_id, c.status, c.delta::text, c.after_spec, c.before_spec,
               p.customer_id, c.row_version, p.plan_end
        FROM pm_change c JOIN pm_project p ON p.id = c.project_id WHERE c.id = $1
        "#,
    )
    .bind(change_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((
        id,
        project_id,
        status,
        delta_text,
        after_spec,
        before_spec,
        p_customer,
        row_version,
        plan_end,
    )) = row
    else {
        return Err(ApiError::new(409, "04_018_DISCLOSURE", "未开放"));
    };
    if p_customer != customer_id || matches!(status.as_str(), "draft" | "review") {
        return Err(ApiError::new(409, "04_018_DISCLOSURE", "未开放"));
    }
    let rights: Option<Value> = sqlx::query_scalar(
        r#"
        SELECT rights FROM pm_member
        WHERE project_id = $1 AND member_id = $2
          AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(project_id)
    .bind(member_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(rights) = rights else {
        return Err(ApiError::new(409, "04_018_DISCLOSURE", "未开放"));
    };
    if !scope_permits(&rights, "change") && !scope_permits(&rights, "changes") {
        return Err(ApiError::new(409, "04_018_DISCLOSURE", "未开放"));
    }
    let delta = delta_text
        .parse::<BigDecimal>()
        .map_err(ApiError::internal)?;
    let summary = after_spec
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(2000)
        .collect::<String>();
    let ends_on = after_spec
        .get("ends_on")
        .and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let original_ends_on = before_spec
        .get("ends_on")
        .and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .unwrap_or(plan_end);
    // 公开里程碑调整摘要：仅返回变更后挂载的里程碑名称/调整后日期/结果，不含内部评估或成本字段
    let milestone_ids: Vec<Uuid> = after_spec
        .get("milestones")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str().and_then(|s| Uuid::parse_str(s).ok()))
                .collect()
        })
        .unwrap_or_default();
    let milestones: Vec<(Uuid, String, String, NaiveDate, String)> = if milestone_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as(
            r#"
            SELECT id, code, title, due_on, result
            FROM pm_milestone
            WHERE project_id = $1 AND id = ANY($2)
            ORDER BY due_on, id
            "#,
        )
        .bind(project_id)
        .bind(&milestone_ids)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?
    };
    let milestone_summary: Vec<Value> = milestones
        .into_iter()
        .map(|(mid, code, title, due, result)| {
            json!({
                "id": mid,
                "code": code,
                "title": title,
                "due_on": due.to_string(),
                "result": result
            })
        })
        .collect();
    Ok(json!({
        "id": id,
        "delta": crate::money(&delta),
        "status": status,
        "summary": summary,
        "ends_on": ends_on.map(|d| d.to_string()),
        "original_ends_on": original_ends_on.to_string(),
        "plan_end": plan_end.to_string(),
        "milestones": milestone_summary,
        "row_version": row_version
    }))
}

/// API-04-014 提交客户验收意见（在线逐项确认/退回；线下凭据须双人复核联动；逾期不自动通过）。
pub async fn portal_decide(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    acceptance_id: Uuid,
    if_match: Option<&str>,
    input: &DecideAcceptance,
) -> AppResult<Value> {
    let (customer_id, member_id) = require_customer(ctx.principal, "04_014_ROUND", 422)?;
    let acceptance = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            Option<Uuid>,
            i32,
            NaiveDate,
            String,
            Option<Uuid>,
            Option<Uuid>,
            Option<Uuid>,
            i64,
        ),
    >(
        r#"
        SELECT id, project_id, milestone_id, round_no, due_on, conclusion, reviewer_id,
               signed_file_id, verified_by, row_version
        FROM pm_acceptance WHERE id = $1 FOR UPDATE
        "#,
    )
    .bind(acceptance_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((
        id,
        project_id,
        milestone_id,
        round_no,
        due_on,
        conclusion,
        reviewer_id,
        signed_file_id,
        verified_by,
        row_version,
    )) = acceptance
    else {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    };
    check_if_match(true, if_match, row_version)?;
    if !member_site_ok_tx(tx, member_id, ctx.principal.site_id, ctx.now).await? {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    let project = match load_project_plain(tx, project_id).await {
        Ok(p) => p,
        Err(_) => return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效")),
    };
    if project.customer_id != customer_id {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    if project.status == "ended" {
        return Err(ApiError::new(
            422,
            "04_014_ROUND",
            "项目已终止，验收轮次不可确认",
        ));
    }
    if project.status == "draft" {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    let rights: Option<Value> = sqlx::query_scalar(
        r#"
        SELECT rights FROM pm_member
        WHERE project_id = $1 AND member_id = $2
          AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(project_id)
    .bind(member_id)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(rights) = rights else {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    };
    if !scope_permits(&rights, "acceptance") {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    if let Some(r) = reviewer_id
        && r != member_id
    {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    if conclusion != "pending" {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    if input.round_no != round_no {
        return Err(ApiError::new(422, "04_014_ROUND", "验收轮次失效"));
    }
    // 与线下凭据双人复核联动：存在线下凭据时须有独立复核人且不得为项目经理；缺失一律拒绝
    if let Some(proof) = signed_file_id {
        let Some(verifier) = verified_by else {
            return Err(ApiError::new(
                422,
                "04_014_ROUND",
                "线下验收凭据缺少复核人，缺复核一律拒绝",
            ));
        };
        if verifier == project.manager_id {
            return Err(ApiError::new(
                422,
                "04_014_ROUND",
                "线下验收复核人不得为项目经理本人",
            ));
        }
        if !verifier_eligible(tx, verifier, ctx.now).await? {
            return Err(ApiError::new(
                422,
                "04_014_ROUND",
                "线下验收复核人须为在职且有项目验收权限的员工",
            ));
        }
        if !hope_contract::service::file_ready(tx, proof).await? {
            return Err(ApiError::new(422, "04_014_ROUND", "线下验收凭据无效"));
        }
    }
    if let Some(comment) = &input.comment {
        crate::require_text("comment", comment, 0, 2000)?;
    }
    // 逐项意见须覆盖本轮全部交付版本，缺项/重复/多余一律拒绝
    let items: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        r#"
        SELECT i.id, i.delivery_id, d.code
        FROM pm_accept_item i JOIN pm_delivery d ON d.id = i.delivery_id
        WHERE i.acceptance_id = $1 ORDER BY i.created_at, i.id
        "#,
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if input.items.len() != items.len() {
        return Err(ApiError::new(422, "04_014_INCOMPLETE", "缺少逐项意见"));
    }
    let mut decisions: Vec<(Uuid, Uuid, String, bool, Option<String>)> = Vec::new();
    let mut seen: Vec<Uuid> = Vec::new();
    for given in &input.items {
        if seen.contains(&given.delivery_id) {
            return Err(ApiError::new(
                422,
                "04_014_INCOMPLETE",
                "逐项意见存在重复交付版本",
            ));
        }
        seen.push(given.delivery_id);
        let Some((item_id, _, code)) = items.iter().find(|(_, d, _)| *d == given.delivery_id)
        else {
            return Err(ApiError::new(
                422,
                "04_014_INCOMPLETE",
                "逐项意见超出本轮验收范围",
            ));
        };
        if let Some(c) = &given.comment {
            crate::require_text("items.comment", c, 0, 500)?;
        }
        decisions.push((
            *item_id,
            given.delivery_id,
            code.clone(),
            given.passed,
            given.comment.clone(),
        ));
    }
    let all_passed = decisions.iter().all(|d| d.3);
    let overall_comment = input
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if !all_passed && overall_comment.is_none() {
        return Err(ApiError::new(422, "04_014_INCOMPLETE", "退回必须说明原因"));
    }
    let today = today_beijing(ctx.now);
    let fix_due = due_or_fallback_due(due_on, ctx.now);
    let mut item_facts = Vec::new();
    for (item_id, delivery_id, code, passed, comment) in &decisions {
        let mut fix_task_id: Option<Uuid> = None;
        if !*passed {
            let task_id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO pm_task
                    (project_id, milestone_id, title, owner_id, planned_hours, start_on, due_on, progress, state, created_at, updated_at)
                VALUES ($1, $2, $3, $4, 0, $5, $6, 0, 'todo', $7, $7)
                RETURNING id
                "#,
            )
            .bind(project_id)
            .bind(milestone_id)
            .bind(format!("整改：{}", code.trim()))
            .bind(project.manager_id)
            .bind(today)
            .bind(fix_due)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            fix_task_id = Some(task_id);
        }
        let issue = if *passed {
            None
        } else {
            Some(
                comment
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| overall_comment.clone())
                    .unwrap_or_else(|| "未通过".to_string()),
            )
        };
        sqlx::query(
            r#"
            UPDATE pm_accept_item
            SET passed = $2, issue = $3, fix_task_id = COALESCE($4, fix_task_id),
                updated_at = $5, row_version = row_version + 1
            WHERE id = $1
            "#,
        )
        .bind(item_id)
        .bind(*passed)
        .bind(&issue)
        .bind(fix_task_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        item_facts.push(json!({
            "delivery_id": delivery_id,
            "passed": passed,
            "issue": issue,
            "fix_task_id": fix_task_id
        }));
    }
    let new_conclusion = if all_passed { "passed" } else { "returned" };
    let rv: i64 = sqlx::query_scalar(
        r#"
        UPDATE pm_acceptance
        SET conclusion = $2, decided_at = $3, comment = $4, reviewer_id = $5,
            updated_at = $3, row_version = row_version + 1
        WHERE id = $1 RETURNING row_version
        "#,
    )
    .bind(id)
    .bind(new_conclusion)
    .bind(ctx.now)
    .bind(&overall_comment)
    .bind(member_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let _ = rv;
    // 退回且项目处于整体验收（提验）阶段：项目 review → running（SM0401-1-A04 客户退回）
    if !all_passed && project.status == "review" {
        sqlx::query(
            "UPDATE pm_project SET status = 'running', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(project_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        write_pm_event(
            tx,
            ctx,
            project_id,
            "project_returned",
            "客户退回验收，项目转入整改",
            Some(json!({"from": "review", "to": "running", "action_code": "SM0401-1-A04", "acceptance_id": id})),
            true,
        )
        .await?;
    }
    write_pm_event(
        tx,
        ctx,
        project_id,
        if all_passed {
            "acceptance_passed"
        } else {
            "acceptance_returned"
        },
        if all_passed {
            "客户确认验收通过"
        } else {
            overall_comment.as_deref().unwrap_or("客户退回验收")
        },
        Some(json!({
            "acceptance_id": id,
            "round_no": round_no,
            "items": item_facts
        })),
        true,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_acceptance.portal_decide",
        "pm_acceptance",
        Some(id),
        Some(json!({"conclusion": "pending", "round_no": round_no})),
        Some(json!({
            "conclusion": new_conclusion,
            "round_no": round_no,
            "reviewer_id": member_id,
            "items": item_facts,
            "comment": overall_comment
        })),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    if all_passed {
        on_acceptance_passed(tx, ctx, &project, id, milestone_id).await?;
    }
    let _ = due_on;
    Ok(json!({
        "conclusion": new_conclusion,
        "decided_at": ctx.now.to_rfc3339()
    }))
}

fn normalize_decision(raw: &str) -> Option<bool> {
    let v = raw.trim().to_ascii_lowercase();
    if matches!(
        v.as_str(),
        "confirm" | "approve" | "agree" | "accept" | "yes" | "确认" | "同意"
    ) {
        return Some(true);
    }
    if matches!(
        v.as_str(),
        "return" | "reject" | "refuse" | "退回" | "不同意" | "拒绝"
    ) {
        return Some(false);
    }
    None
}

/// API-04-016 客户确认项目变更（仅待客户确认；涉及金额仍以生效合同变更为准）。
pub async fn portal_change_decide(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    change_id: Uuid,
    if_match: Option<&str>,
    input: &ChangeDecision,
) -> AppResult<Value> {
    let (customer_id, member_id) = require_customer(ctx.principal, "04_016_SCOPE", 422)?;
    let row = sqlx::query_as::<_, (Uuid, String, String, String, Value, Option<Uuid>, i64)>(
        "SELECT project_id, request_no, status, delta::text, after_spec, contract_change_id, row_version FROM pm_change WHERE id = $1 FOR UPDATE",
    )
    .bind(change_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((
        project_id,
        request_no,
        status,
        delta_text,
        after_spec,
        contract_change_id,
        row_version,
    )) = row
    else {
        return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围"));
    };
    check_if_match(true, if_match, row_version)?;
    if !member_site_ok_tx(tx, member_id, ctx.principal.site_id, ctx.now).await? {
        return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围"));
    }
    let project = match load_project_plain(tx, project_id).await {
        Ok(p) => p,
        Err(_) => return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围")),
    };
    if project.customer_id != customer_id {
        return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围"));
    }
    let rights: Option<Value> = sqlx::query_scalar(
        r#"
        SELECT rights FROM pm_member
        WHERE project_id = $1 AND member_id = $2
          AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(project_id)
    .bind(member_id)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(rights) = rights else {
        return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围"));
    };
    if !scope_permits(&rights, "change") && !scope_permits(&rights, "changes") {
        return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围"));
    }
    if status != "customer" {
        return Err(ApiError::new(422, "04_016_SCOPE", "不在确认范围"));
    }
    let Some(confirmed) = normalize_decision(&input.decision) else {
        return Err(ApiError::invalid_field(
            "decision",
            "decision 须为确认或退回",
        ));
    };
    let delta = delta_text
        .parse::<BigDecimal>()
        .map_err(ApiError::internal)?;
    let new_ends_on = after_spec
        .get("ends_on")
        .and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let previous_plan_end = project.plan_end;
    let mut replaced_plan_end = false;
    let new_status = if confirmed {
        let mut proof_id: Option<Uuid> = None;
        if let Some(evidence) = input.evidence_id {
            if !hope_contract::service::file_ready(tx, evidence).await? {
                return Err(ApiError::invalid_field("evidence_id", "确认依据文件无效"));
            }
            proof_id = Some(evidence);
        }
        sqlx::query(
            "UPDATE pm_change SET status = 'running', client_proof_id = COALESCE($2, client_proof_id), updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(change_id)
        .bind(proof_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        // 更新基线：变更确认后把新交期 ends_on 回传项目并替换旧计划完成日（金额以生效合同变更为准）
        if let Some(ends_on) = new_ends_on
            && ends_on != project.plan_end
        {
            sqlx::query(
                "UPDATE pm_project SET plan_end = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(project_id)
            .bind(ends_on)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            replaced_plan_end = true;
        }
        "running"
    } else {
        let reason = input
            .reason
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ApiError::invalid_field("reason", "退回必须填写原因"))?;
        crate::require_text("reason", reason, 1, 500)?;
        sqlx::query(
            "UPDATE pm_change SET status = 'draft', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(change_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        "draft"
    };
    let final_plan_end = if replaced_plan_end {
        new_ends_on.unwrap_or(previous_plan_end)
    } else {
        previous_plan_end
    };
    let ends_on_text = new_ends_on.map(|d| d.to_string());
    let baseline_facts = json!({
        "ends_on": ends_on_text.clone(),
        "plan_end_from": previous_plan_end.to_string(),
        "plan_end_to": final_plan_end.to_string(),
        "plan_end_replaced": replaced_plan_end
    });
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        "pm_change.portal_decision",
        "pm_change",
        Some(change_id),
        Some(json!({"status": status, "plan_end": previous_plan_end.to_string()})),
        Some(json!({
            "status": new_status,
            "decision": input.decision.trim(),
            "reason": input.reason,
            "delta": crate::money(&delta),
            "contract_change_pending": delta != 0 && contract_change_id.is_none(),
            "member_id": member_id,
            "baseline": baseline_facts.clone()
        })),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        if confirmed {
            "change_confirmed"
        } else {
            "change_returned"
        },
        input
            .reason
            .as_deref()
            .map(str::trim)
            .unwrap_or(if confirmed {
                "客户确认项目变更"
            } else {
                "客户退回项目变更"
            }),
        Some(json!({
            "change_id": change_id,
            "request_no": request_no,
            "from": status,
            "to": new_status,
            "action_code": if confirmed { "SM0411-1-A05" } else { "SM0411-1-A06" },
            "history_id": audit_id,
            "delta": crate::money(&delta),
            "contract_change_pending": delta != 0 && contract_change_id.is_none(),
            "baseline": baseline_facts
        })),
        true,
    )
    .await?;
    Ok(json!({
        "status": new_status,
        "ends_on": ends_on_text,
        "previous_plan_end": previous_plan_end.to_string(),
        "plan_end": final_plan_end.to_string(),
        "plan_end_replaced": replaced_plan_end
    }))
}
