use std::str::FromStr;

use bigdecimal::{BigDecimal, RoundingMode};
use chrono::{DateTime, Duration, TimeZone, Utc};
use hope_core::{ApiError, AppResult};
use hope_db::audit::{self, AuditEvent};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::cms::{staff_account_of, upsert_todo};
use crate::models::{
    AddContact, AdvanceStage, BatchAssign, CmsActionReq, ConvertLead, CreateCollaborator,
    CreateCustomer, CreateFollow, CreateFollowPlan, CreateLead, CreateOpportunity, CreatePool,
    CreateQuote, FollowRevisionReq, PatchCustomer, PatchLead, PatchOpportunity, PlanActionReq,
    PoolActionReq, PoolClaim, ProtectionReq, QuoteLineInput, ReasonOnly, TransferCustomer,
};
use crate::{new_code, redacted_value, require_text};

fn round2(v: &BigDecimal) -> BigDecimal {
    v.with_scale_round(2, RoundingMode::HalfUp)
}

fn money(v: &BigDecimal) -> String {
    format!("{:.2}", round2(v))
}

fn parse_decimal(field: &str, raw: &str, max_int_digits: usize) -> AppResult<BigDecimal> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_field(field, "金额/数值不能为空"));
    }
    let d = BigDecimal::from_str(trimmed)
        .map_err(|_| ApiError::invalid_field(field, "十进制数值格式非法"))?;
    if d < 0 {
        return Err(ApiError::invalid_field(field, "不得为负数"));
    }
    let int_part = trimmed
        .split('.')
        .next()
        .unwrap_or("0")
        .trim_start_matches('0');
    if int_part.len() > max_int_digits {
        return Err(ApiError::invalid_field(field, "整数位超限"));
    }
    Ok(d)
}

pub(crate) struct EmployeeInfo {
    pub dept_id: Uuid,
    pub employee_id: Uuid,
}

async fn require_assignable_employee(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
    now: DateTime<Utc>,
    actor_entity: Option<Uuid>,
) -> AppResult<EmployeeInfo> {
    let row = sqlx::query_as::<_, (String, bool, bool, Option<Uuid>, Option<Uuid>)>(
        r#"
        SELECT e.state, e.on_duty, e.accepts_lead, a.dept_id, d.entity_id
        FROM org_employee e
        LEFT JOIN org_assignment a ON a.employee_id = e.id AND a.primary_job
             AND a.starts_at <= $2 AND (a.ends_at IS NULL OR a.ends_at > $2)
        LEFT JOIN org_dept d ON d.id = a.dept_id
        WHERE e.id = $1
        "#,
    )
    .bind(employee_id)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("employee_id", "员工不存在"))?;
    if row.0 != "active" {
        return Err(ApiError::state_conflict("02_003_EMPLOYEE", "接收人非在职"));
    }
    if !row.1 || !row.2 {
        return Err(ApiError::state_conflict(
            "02_003_EMPLOYEE",
            "接收人暂停接收或未在岗",
        ));
    }
    let Some(dept_id) = row.3 else {
        return Err(ApiError::state_conflict(
            "02_003_EMPLOYEE",
            "接收人无有效主岗",
        ));
    };
    if let (Some(actor_entity), Some(target_entity)) = (actor_entity, row.4)
        && actor_entity != target_entity
    {
        return Err(ApiError::state_conflict(
            "02_003_EMPLOYEE",
            "接收人不在当前主体范围",
        ));
    }
    Ok(EmployeeInfo {
        dept_id,
        employee_id,
    })
}

async fn pool_for_kind(
    tx: &mut Transaction<'_, Postgres>,
    kind: &str,
    pool_id: Option<Uuid>,
) -> AppResult<Option<(Uuid, i32, i32, i32, i32, i32)>> {
    if let Some(pid) = pool_id {
        let row = sqlx::query_as::<_, (String, String, i32, i32, i32, i32, i32)>(
            "SELECT id::text, kind, first_hours, lead_days, customer_days, cooldown_days, daily_limit FROM crm_pool WHERE id = $1 AND enabled",
        )
        .bind(pid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(r) = row {
            if r.1 != kind {
                return Err(ApiError::invalid_field("pool_id", "公海池类型不匹配"));
            }
            return Ok(Some((pid, r.2, r.3, r.4, r.5, r.6)));
        }
        return Ok(None);
    }
    let row = sqlx::query_as::<_, (Uuid, i32, i32, i32, i32, i32)>(
        "SELECT id, first_hours, lead_days, customer_days, cooldown_days, daily_limit FROM crm_pool WHERE kind = $1 AND enabled ORDER BY created_at ASC LIMIT 1",
    )
    .bind(kind)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(row)
}

// ---------------------------------------------------------------------------
// 线索
// ---------------------------------------------------------------------------

/// API-02-002 新建线索：至少一种有效联系方式，首来源不可改写。
pub async fn create_lead(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateLead,
) -> AppResult<(Uuid, String, i64)> {
    require_text("title", &input.title, 1, 200)?;
    require_text("source", &input.source, 1, 64)?;
    if let Some(c) = &input.company {
        require_text("company", c, 0, 180)?;
    }
    let mobile = input
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if mobile.is_none() && email.is_none() {
        return Err(ApiError::state_conflict(
            "02_002_CONTACT",
            "缺少有效联系方式",
        ));
    }
    if let Some(m) = &mobile
        && (m.len() > 32 || m.chars().count() < 5)
    {
        return Err(ApiError::invalid_field("phone", "电话格式非法"));
    }
    if let Some(e) = &email
        && (e.len() > 254 || !e.contains('@'))
    {
        return Err(ApiError::invalid_field("email", "邮箱格式非法"));
    }
    // 查重：同联系方式已有未转化线索或客户时需人工核验
    let dup: bool = if let Some(m) = &mobile {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_lead WHERE (mobile = $1 OR landline = $1) AND status NOT IN ('converted', 'invalid') AND merged_to IS NULL)",
        )
        .bind(m)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else if let Some(e) = &email {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_lead WHERE email = $1 AND status NOT IN ('converted', 'invalid') AND merged_to IS NULL)",
        )
        .bind(e)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        false
    };
    if !dup {
        let dup_customer: bool = if let Some(m) = &mobile {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM crm_contact_method m JOIN crm_customer_contact cc ON cc.contact_id = m.contact_id JOIN crm_customer c ON c.id = cc.customer_id WHERE m.kind IN ('phone','mobile') AND m.value = $1 AND c.deleted_at IS NULL AND c.merged_to IS NULL)",
            )
            .bind(m)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        } else if let Some(e) = &email {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM crm_contact_method m JOIN crm_customer_contact cc ON cc.contact_id = m.contact_id JOIN crm_customer c ON c.id = cc.customer_id WHERE m.kind = 'email' AND m.value = $1 AND c.deleted_at IS NULL AND c.merged_to IS NULL)",
            )
            .bind(e)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        } else {
            false
        };
        if dup_customer {
            return Err(ApiError::state_conflict("02_002_MATCH", "需人工核验身份"));
        }
    }
    if dup {
        return Err(ApiError::state_conflict("02_002_MATCH", "需人工核验身份"));
    }
    let code = new_code("L", ctx.now);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_lead
            (code, title, company, mobile, email, first_source, last_source, status, assignment, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $6, 'new', 'pending', $7, $7)
        RETURNING id
        "#,
    )
    .bind(&code)
    .bind(input.title.trim())
    .bind(input.company.as_deref().map(str::trim))
    .bind(mobile.as_deref())
    .bind(email.as_deref())
    .bind(input.source.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for pid in &input.product_ids {
        let ok: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pr_product WHERE id = $1 AND active)")
                .bind(pid)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field(
                "product_ids",
                "意向产品不存在或已停用",
            ));
        }
        sqlx::query(
            "INSERT INTO crm_intent (lead_id, product_id, created_at, updated_at) VALUES ($1, $2, $3, $3) ON CONFLICT (lead_id, product_id) DO NOTHING",
        )
        .bind(id)
        .bind(pid)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.create",
        "crm_lead",
        Some(id),
        None,
        Some(json!({"code": code, "title": input.title.trim(), "source": input.source.trim(), "status": "new", "assignment": "pending"})),
    )
    .await?;
    Ok((id, "pending".to_string(), 1))
}

/// API-02-030 修改线索基础资料。
pub async fn patch_lead(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchLead,
) -> AppResult<(Uuid, i64)> {
    if input.company.is_none() && input.person.is_none() && input.region.is_none() {
        return Err(ApiError::state_conflict("02_030_EMPTY", "无变更字段"));
    }
    let row = sqlx::query_as::<_, (Option<String>, Option<String>, Option<String>, i64, String)>(
        "SELECT company, person, region, row_version, status FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.3)?;
    if row.4 == "converted" {
        return Err(ApiError::state_conflict(
            "02_030_LOCKED",
            "已转化线索不可修改",
        ));
    }
    let new_company = input
        .company
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.0.clone());
    let new_person = input
        .person
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.1.clone());
    let new_region = input
        .region
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.2.clone());
    let rv = row.3 + 1;
    sqlx::query(
        "UPDATE crm_lead SET company = $2, person = $3, region = $4, updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(&new_company)
    .bind(&new_person)
    .bind(&new_region)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.update",
        "crm_lead",
        Some(id),
        Some(json!({"company": row.0, "person": row.1, "region": row.2})),
        Some(json!({"company": new_company, "person": new_person, "region": new_region})),
    )
    .await?;
    Ok((id, rv))
}

async fn ensure_first_follow_todo(
    tx: &mut Transaction<'_, Postgres>,
    lead_id: Uuid,
    code: &str,
    owner_employee: Uuid,
    due_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let Some(acc) = staff_account_of(tx, owner_employee).await? else {
        return Ok(());
    };
    upsert_todo(
        tx,
        now,
        &crate::cms::TodoSpec {
            object_type: "crm_lead",
            object_id: lead_id,
            node_key: "first_follow",
            account_id: acc,
            title: &format!("首次跟进线索 {code}"),
            due_at: Some(due_at),
        },
    )
    .await?;
    Ok(())
}

/// API-02-003 批量分配/转交线索：首分配启动 24 小时计时，转交不重置待办与时限。
pub async fn batch_assign_leads(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &BatchAssign,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    if input.items.is_empty() || input.items.len() > 200 {
        return Err(ApiError::conflict("02_003_BATCH", "批次不能为空或超限"));
    }
    let mut results = Vec::new();
    for item in &input.items {
        let act = "crm_lead.assign";
        let res = assign_one_lead(tx, ctx, item, input.reason.trim()).await;
        match res {
            Ok(rv) => results.push(json!({"id": item.lead_id, "ok": true, "row_version": rv})),
            Err(e) if matches!(e.status, 409 | 412 | 422 | 428) => results.push(json!({
                "id": item.lead_id,
                "ok": false,
                "code": e.code,
                "row_version": Value::Null
            })),
            Err(e) => return Err(e),
        }
        let _ = act;
    }
    Ok(json!({"results": results}))
}

async fn assign_one_lead(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    item: &crate::models::AssignItem,
    reason: &str,
) -> AppResult<i64> {
    let lead = sqlx::query_as::<_, (Option<Uuid>, String, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>, i64, String)>(
        "SELECT owner_id, status, assignment, assigned_at, reclaim_at, row_version, code FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(item.lead_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if lead.5 != item.row_version {
        return Err(ApiError::stale_version());
    }
    if matches!(lead.1.as_str(), "converted" | "invalid") {
        return Err(ApiError::conflict("02_003_BATCH", "已终态线索不可分配"));
    }
    if lead.0 == Some(item.employee_id) {
        // 同一负责人重复提交保持幂等：不搬移待办，不写新归属流水。
        return Ok(lead.5);
    }
    let info =
        require_assignable_employee(tx, item.employee_id, ctx.now, ctx.principal.entity_id).await?;
    let (first_hours, _lead_days) = pool_for_kind(tx, "lead", None)
        .await?
        .map(|p| (p.1, p.2))
        .unwrap_or((24, 7));
    let assigned_at = lead.3.unwrap_or(ctx.now);
    let due_at = lead
        .4
        .unwrap_or(assigned_at + Duration::hours(first_hours as i64));
    let new_reclaim = if lead.4.is_some() {
        lead.4
    } else {
        Some(due_at)
    };
    let rv = lead.5 + 1;
    sqlx::query(
        "UPDATE crm_lead SET owner_id = $2, dept_id = $3, assignment = 'assigned', assigned_at = $4, reclaim_at = $5, updated_at = $6, row_version = $7 WHERE id = $1",
    )
    .bind(item.lead_id)
    .bind(item.employee_id)
    .bind(info.dept_id)
    .bind(assigned_at)
    .bind(new_reclaim)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        r#"
        INSERT INTO crm_assignment
            (lead_id, action, prior_owner, new_owner, actor_id, action_key, reason, effective_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $8)
        "#,
    )
    .bind(item.lead_id)
    .bind(if lead.0.is_some() { "transfer" } else { "assign" })
    .bind(lead.0)
    .bind(item.employee_id)
    .bind(ctx.principal.employee_id)
    .bind(format!("assign:{}:{}", ctx.trace_key, item.lead_id))
    .bind(reason)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 同一待办转交：标识不变、时限起算不变，仅更新责任人/标题。
    ensure_first_follow_todo(tx, item.lead_id, &lead.6, item.employee_id, due_at, ctx.now).await?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.assign",
        "crm_lead",
        Some(item.lead_id),
        Some(json!({"owner_id": lead.0, "assignment": lead.2})),
        Some(json!({
            "owner_id": item.employee_id,
            "assignment": "assigned",
            "dept_id": info.dept_id,
            "assigned_at": assigned_at,
            "reclaim_at": new_reclaim,
            "reason": reason
        })),
    )
    .await?;
    Ok(rv)
}

/// 线索业务状态流转（SM0201-1-A02/A03/A04/A05/A06/A08~A11）。
pub async fn transition_lead(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    action_code: &str,
    input: &ReasonOnly,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (String, i64, String)>(
        "SELECT status, row_version, assignment FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let to = match (row.0.as_str(), act.as_str()) {
        ("working", "sm0201-1-a02") | ("deferred", "sm0201-1-a03") => "valid",
        ("working", "sm0201-1-a04") | ("valid", "sm0201-1-a05") => "deferred",
        ("deferred", "sm0201-1-a06") => "working",
        ("new", "sm0201-1-a08")
        | ("working", "sm0201-1-a09")
        | ("deferred", "sm0201-1-a10")
        | ("valid", "sm0201-1-a11") => "invalid",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    if to == "invalid" {
        require_text("reason", &input.reason, 1, 500)?;
    }
    let rv = row.1 + 1;
    sqlx::query(
        "UPDATE crm_lead SET status = $2, invalid_reason = CASE WHEN $2 = 'invalid' THEN $3 ELSE invalid_reason END, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(if to == "invalid" { Some(input.reason.trim()) } else { None })
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if to == "invalid" {
        sqlx::query("UPDATE desk_todo SET status = 'void', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'crm_lead' AND object_id = $1 AND status = 'open'")
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.transition",
        "crm_lead",
        Some(id),
        Some(json!({"status": row.0, "assignment": row.2})),
        Some(json!({"status": to, "action_code": act, "reason": input.reason})),
    )
    .await?;
    Ok(json!({"id": id, "status": to, "row_version": rv, "action_code": act}))
}

/// API-02-038 线索入池（SM0201-2-A03/A04）：保护期内拒绝回收。
pub async fn lead_to_pool(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PoolActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let lead = sqlx::query_as::<_, (String, String, Option<Uuid>, i64, Option<Uuid>)>(
        "SELECT status, assignment, owner_id, row_version, pool_id FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, lead.3)?;
    if matches!(lead.0.as_str(), "converted" | "invalid") {
        return Err(ApiError::state_conflict("02_038_STATE", "终态线索不可入池"));
    }
    if lead.1 == "pool" {
        return Err(ApiError::state_conflict("02_038_STATE", "线索已在公海"));
    }
    let protected: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_protection WHERE lead_id = $1 AND starts_at <= $2 AND ends_at > $2 AND revoked_at IS NULL)",
    )
    .bind(id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if protected {
        return Err(ApiError::conflict("02_038_PROTECTED", "保护期内不可入池"));
    }
    let Some(pool) = pool_for_kind(tx, "lead", input.pool_id).await? else {
        return Err(ApiError::conflict("02_038_POOL", "无可用线索公海池"));
    };
    let rv = lead.3 + 1;
    sqlx::query(
        "UPDATE crm_lead SET assignment = 'pool', owner_id = NULL, dept_id = NULL, pool_id = $2, reclaim_at = NULL, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(pool.0)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        r#"
        INSERT INTO crm_assignment
            (lead_id, action, prior_owner, new_owner, pool_id, actor_id, action_key, reason, effective_at, created_at, updated_at)
        VALUES ($1, 'pool', $2, NULL, $3, $4, $5, $6, $7, $7, $7)
        "#,
    )
    .bind(id)
    .bind(lead.2)
    .bind(pool.0)
    .bind(ctx.principal.employee_id)
    .bind(format!("pool:{}:{}", ctx.trace_key, id))
    .bind(input.reason.trim())
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("UPDATE desk_todo SET status = 'void', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'crm_lead' AND object_id = $1 AND status = 'open'")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.pool",
        "crm_lead",
        Some(id),
        Some(json!({"assignment": lead.1, "owner_id": lead.2})),
        Some(json!({"assignment": "pool", "pool_id": pool.0, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"id": id, "assignment": "pool", "row_version": rv}))
}

/// API-02-006 线索转化（仅有效线索一次转化）。
pub async fn convert_lead(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &ConvertLead,
) -> AppResult<Value> {
    let lead = sqlx::query_as::<_, (String, Option<Uuid>, Option<Uuid>, String, Option<String>, Option<String>, Option<String>, Option<String>, i64)>(
        "SELECT status, owner_id, dept_id, code, company, person, mobile, email, row_version FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, lead.8)?;
    if lead.0 == "converted" {
        return Err(ApiError::conflict("02_006_CONVERSION", "线索已转化"));
    }
    if lead.0 != "valid" {
        return Err(ApiError::conflict("02_006_INVALID_LEAD", "尚未核实"));
    }
    if input.customer_id.is_some() == input.new_name.is_some() {
        return Err(ApiError::invalid_field(
            "new_name",
            "已有客户与新建参数必须二选一",
        ));
    }
    let actor_emp = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可转化线索"))?;
    let owner_id = lead.1.unwrap_or(actor_emp);
    let dept_id = lead.2;
    let (customer_id, new_customer) = if let Some(cid) = input.customer_id {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND merged_to IS NULL)",
        )
        .bind(cid)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::invalid_field("customer_id", "客户不存在"));
        }
        (cid, false)
    } else {
        let name = input.new_name.as_deref().unwrap_or("").trim();
        require_text("new_name", name, 1, 180)?;
        let kind = input.kind.as_deref().unwrap_or("enterprise");
        require_text("kind", kind, 1, 32)?;
        let code = new_code("CU", ctx.now);
        let cid: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO crm_customer
                (code, name, kind, first_source, lifecycle, ownership, owner_id, dept_id, created_at, updated_at)
            VALUES ($1, $2, $3, '销售线索转化', 'prospect', 'private', $4, $5, $6, $6)
            RETURNING id
            "#,
        )
        .bind(&code)
        .bind(name)
        .bind(kind)
        .bind(owner_id)
        .bind(dept_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        (cid, true)
    };
    let contact_id = if let Some(cid) = input.contact_id {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_contact WHERE id = $1)")
                .bind(cid)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::invalid_field("contact_id", "联系人不存在"));
        }
        Some(cid)
    } else if let Some(person) = lead
        .5
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(lead.4.as_deref().filter(|s| !s.trim().is_empty()))
    {
        let cid: Uuid = sqlx::query_scalar(
            "INSERT INTO crm_contact (name, created_at, updated_at) VALUES ($1, $2, $2) RETURNING id",
        )
        .bind(person.trim())
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(m) = &lead.6 {
            sqlx::query("INSERT INTO crm_contact_method (contact_id, kind, value, is_primary, created_at, updated_at) VALUES ($1, 'phone', $2, true, $3, $3) ON CONFLICT DO NOTHING")
                .bind(cid)
                .bind(m)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
        if let Some(e) = &lead.7 {
            sqlx::query("INSERT INTO crm_contact_method (contact_id, kind, value, is_primary, created_at, updated_at) VALUES ($1, 'email', $2, true, $3, $3) ON CONFLICT DO NOTHING")
                .bind(cid)
                .bind(e)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
        sqlx::query(
            "INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag, created_at, updated_at) VALUES ($1, $2, $3, true, $4, $4)",
        )
        .bind(customer_id)
        .bind(cid)
        .bind(json!(["primary"]))
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        Some(cid)
    } else {
        None
    };
    let conversion_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_conversion (lead_id, customer_id, contact_id, employee_id, converted_at, new_customer, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $5, $5) RETURNING id",
    )
    .bind(id)
    .bind(customer_id)
    .bind(contact_id)
    .bind(actor_emp)
    .bind(ctx.now)
    .bind(new_customer)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| {
        if let sqlx::Error::Database(db) = &e
            && db.code().as_deref() == Some("23505")
        {
            ApiError::conflict("02_006_CONVERSION", "线索已转化")
        } else {
            ApiError::internal(e)
        }
    })?;
    let rv = lead.8 + 1;
    sqlx::query(
        "UPDATE crm_lead SET status = 'converted', updated_at = $2, row_version = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("UPDATE desk_todo SET status = 'done', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'crm_lead' AND object_id = $1 AND status = 'open'")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.convert",
        "crm_lead",
        Some(id),
        Some(json!({"status": lead.0, "code": lead.3})),
        Some(json!({"status": "converted", "customer_id": customer_id, "new_customer": new_customer, "conversion_id": conversion_id})),
    )
    .await?;
    Ok(json!({
        "customer_id": customer_id,
        "conversion_id": conversion_id,
        "row_version": rv
    }))
}

// ---------------------------------------------------------------------------
// 客户、联系人、保护与协作
// ---------------------------------------------------------------------------

/// API-02-007 登记企业客户。
pub async fn create_customer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateCustomer,
) -> AppResult<(Uuid, i64)> {
    require_text("name", &input.name, 1, 180)?;
    require_text("kind", &input.kind, 1, 32)?;
    require_text("source", &input.source, 1, 64)?;
    let credit_code = input
        .credit_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(cc) = &credit_code {
        require_text("credit_code", cc, 1, 32)?;
        let dup: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_customer WHERE credit_code = $1)")
                .bind(cc)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if dup {
            return Err(ApiError::conflict("02_007_CREDIT", "信用代码重复"));
        }
    }
    if let Some(pid) = input.parent_id {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND merged_to IS NULL)",
        )
        .bind(pid)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::invalid_field("parent_id", "上级集团不存在"));
        }
    }
    let owner_id = ctx.principal.employee_id;
    let code = new_code("CU", ctx.now);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_customer
            (code, name, kind, credit_code, parent_id, first_source, lifecycle, ownership,
             owner_id, dept_id, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 'prospect', 'private', $7, $8, $9, $9)
        RETURNING id
        "#,
    )
    .bind(&code)
    .bind(input.name.trim())
    .bind(input.kind.trim())
    .bind(credit_code.as_deref())
    .bind(input.parent_id)
    .bind(input.source.trim())
    .bind(owner_id)
    .bind(ctx.principal.primary_dept_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_customer.create",
        "crm_customer",
        Some(id),
        None,
        Some(json!({"code": code, "name": input.name.trim(), "kind": input.kind.trim(), "lifecycle": "prospect", "ownership": "private"})),
    )
    .await?;
    Ok((id, 1))
}

/// API-02-031 修改客户档案基础资料。
pub async fn patch_customer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchCustomer,
) -> AppResult<(Uuid, i64)> {
    if input.name.is_none()
        && input.short_name.is_none()
        && input.industry.is_none()
        && input.scale.is_none()
        && input.region.is_none()
    {
        return Err(ApiError::state_conflict("02_031_EMPTY", "无变更字段"));
    }
    let row = sqlx::query_as::<_, (String, Option<String>, Option<String>, Option<String>, Option<String>, i64)>(
        "SELECT name, short_name, industry, scale, region, row_version FROM crm_customer WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.5)?;
    let new_name = input
        .name
        .as_deref()
        .map(str::trim)
        .unwrap_or(&row.0)
        .to_string();
    require_text("name", &new_name, 1, 200)?;
    let new_short = input
        .short_name
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.1.clone());
    let new_industry = input
        .industry
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.2.clone());
    let new_scale = input
        .scale
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.3.clone());
    let new_region = input
        .region
        .as_deref()
        .map(str::trim)
        .map(str::to_string)
        .or(row.4.clone());
    let rv = row.5 + 1;
    sqlx::query(
        "UPDATE crm_customer SET name = $2, short_name = $3, industry = $4, scale = $5, region = $6, updated_at = $7, row_version = $8 WHERE id = $1",
    )
    .bind(id)
    .bind(&new_name)
    .bind(&new_short)
    .bind(&new_industry)
    .bind(&new_scale)
    .bind(&new_region)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_customer.update",
        "crm_customer",
        Some(id),
        Some(json!({"name": row.0, "short_name": row.1})),
        Some(json!({"name": new_name, "short_name": new_short})),
    )
    .await?;
    Ok((id, rv))
}

fn mask_contact(kind: &str, value: &str) -> String {
    if kind == "email" {
        hope_core::redact::mask_email(value)
    } else {
        hope_core::redact::mask_phone(value)
    }
}

/// API-02-008 客户全景（B2 仅已落地业务对象；合同与回款由后续批次补充）。
pub async fn customer_overview(pool: &PgPool, id: Uuid) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (String, String, Option<Uuid>, Option<Uuid>)>(
        "SELECT name, lifecycle, owner_id, dept_id FROM crm_customer WHERE id = $1 AND merged_to IS NULL",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict("02_008_CUSTOMER", "客户不可见"))?;
    let contacts = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
        r#"
        SELECT c.name,
               COALESCE((SELECT m.kind FROM crm_contact_method m WHERE m.contact_id = c.id ORDER BY m.is_primary DESC, m.created_at ASC LIMIT 1), ''),
               COALESCE((SELECT m.value FROM crm_contact_method m WHERE m.contact_id = c.id ORDER BY m.is_primary DESC, m.created_at ASC LIMIT 1), '')
        FROM crm_customer_contact cc
        JOIN crm_contact c ON c.id = cc.contact_id
        WHERE cc.customer_id = $1
        ORDER BY cc.main_flag DESC, c.name ASC
        "#,
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let contacts: Vec<Value> = contacts
        .into_iter()
        .map(|(name, kind, value)| {
            let kind = kind.unwrap_or_default();
            let value = value.unwrap_or_default();
            json!({
                "name": name,
                "masked": if value.is_empty() { "***".to_string() } else { mask_contact(&kind, &value) }
            })
        })
        .collect();
    let opps: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM crm_opportunity WHERE customer_id = $1 ORDER BY created_at DESC",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(json!({
        "name": row.0,
        "lifecycle": row.1,
        "owner_id": row.2,
        "dept_id": row.3,
        "contacts": contacts,
        "opportunities": opps,
        "contracts": [],
        "outstanding": null
    }))
}

/// API-02-009 登记客户联系人，主联系人同事务切换。
pub async fn add_contact(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    customer_id: Uuid,
    input: &AddContact,
) -> AppResult<Value> {
    if input.contact_id.is_none()
        && input
            .name
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
    {
        return Err(ApiError::invalid_field("name", "姓名或复用联系人必填"));
    }
    if input.roles.is_empty() {
        return Err(ApiError::invalid_field("roles", "联系人角色至少一项"));
    }
    for r in &input.roles {
        require_text("roles", r, 1, 32)?;
    }
    let customer = sqlx::query_as::<_, (i64, Option<Uuid>)>(
        "SELECT row_version, owner_id FROM crm_customer WHERE id = $1 AND merged_to IS NULL FOR UPDATE",
    )
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let contact_id = if let Some(cid) = input.contact_id {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_contact WHERE id = $1)")
                .bind(cid)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::state_conflict("02_009_IDENTITY", "关联身份冲突"));
        }
        cid
    } else {
        let name = input.name.as_deref().unwrap_or("").trim();
        require_text("name", name, 1, 100)?;
        sqlx::query_scalar(
            "INSERT INTO crm_contact (name, created_at, updated_at) VALUES ($1, $2, $2) RETURNING id",
        )
        .bind(name)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    };
    for m in &input.methods {
        require_text("kind", &m.kind, 1, 20)?;
        require_text("value", &m.value, 1, 254)?;
        sqlx::query(
            "INSERT INTO crm_contact_method (contact_id, kind, value, is_primary, created_at, updated_at) VALUES ($1, $2, $3, false, $4, $4) ON CONFLICT (contact_id, kind, value) DO NOTHING",
        )
        .bind(contact_id)
        .bind(m.kind.trim())
        .bind(m.value.trim())
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    if input.main_flag {
        sqlx::query(
            "UPDATE crm_customer_contact SET main_flag = false, updated_at = $3, row_version = row_version + 1 WHERE customer_id = $1 AND contact_id <> $2 AND main_flag",
        )
        .bind(customer_id)
        .bind(contact_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM crm_customer_contact WHERE customer_id = $1 AND contact_id = $2 FOR UPDATE",
    )
    .bind(customer_id)
    .bind(contact_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let relation_id = match existing {
        Some(rid) => {
            sqlx::query(
                "UPDATE crm_customer_contact SET roles = $2, main_flag = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(rid)
            .bind(json!(input.roles))
            .bind(input.main_flag)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            rid
        }
        None => sqlx::query_scalar(
            "INSERT INTO crm_customer_contact (customer_id, contact_id, roles, main_flag, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $5) RETURNING id",
        )
        .bind(customer_id)
        .bind(contact_id)
        .bind(json!(input.roles))
        .bind(input.main_flag)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?,
    };
    let rv = customer.0 + 1;
    sqlx::query("UPDATE crm_customer SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(customer_id)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_contact.add",
        "crm_customer",
        Some(customer_id),
        None,
        Some(json!({"contact_id": contact_id, "relation_id": relation_id, "main_flag": input.main_flag, "roles": input.roles})),
    )
    .await?;
    Ok(json!({"contact_id": contact_id, "relation_id": relation_id, "row_version": rv}))
}

/// API-02-012 客户保护期：仅有效期内阻止自动回收。
pub async fn create_protection(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    customer_id: Uuid,
    input: &ProtectionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    if input.ends_at <= input.starts_at || input.ends_at <= ctx.now {
        return Err(ApiError::state_conflict("02_012_PROTECT", "保护期限不合规"));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND merged_to IS NULL)",
    )
    .bind(customer_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !exists {
        return Err(ApiError::not_found());
    }
    let granted_by = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可登记保护期"))?;
    let protection_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_protection (customer_id, reason, starts_at, ends_at, granted_by, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $6) RETURNING id",
    )
    .bind(customer_id)
    .bind(input.reason.trim())
    .bind(input.starts_at)
    .bind(input.ends_at)
    .bind(granted_by)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let review_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_review (kind, customer_id, applicant_id, evidence, decision, state, handled_at, created_at, updated_at)
        VALUES ('protection', $1, $2, $3, '保护期登记', 'approved', $4, $4, $4)
        RETURNING id
        "#,
    )
    .bind(customer_id)
    .bind(granted_by)
    .bind(json!({"protection_id": protection_id, "reason": input.reason.trim(), "starts_at": input.starts_at, "ends_at": input.ends_at}))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_protection.create",
        "crm_customer",
        Some(customer_id),
        None,
        Some(json!({"protection_id": protection_id, "review_id": review_id, "starts_at": input.starts_at, "ends_at": input.ends_at, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"review_id": review_id, "protection_id": protection_id}))
}

/// API-02-011 授予客户协作：不改变客户归属。
pub async fn create_collaborator(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    customer_id: Uuid,
    input: &CreateCollaborator,
) -> AppResult<Value> {
    require_text("role", &input.role, 1, 32)?;
    if input.grants.is_empty() {
        return Err(ApiError::state_conflict("02_011_GRANT", "授权项不能为空"));
    }
    if let Some(end) = input.ends_at
        && end <= ctx.now
    {
        return Err(ApiError::invalid_field(
            "ends_at",
            "协作截止时间必须晚于当前",
        ));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND merged_to IS NULL)",
    )
    .bind(customer_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !exists {
        return Err(ApiError::not_found());
    }
    let emp = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT e.state, d.entity_id FROM org_employee e LEFT JOIN org_assignment a ON a.employee_id = e.id AND a.primary_job AND (a.ends_at IS NULL OR a.ends_at > $2) LEFT JOIN org_dept d ON d.id = a.dept_id WHERE e.id = $1",
    )
    .bind(input.employee_id)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("employee_id", "协作员工不存在"))?;
    if emp.0 == "departed" || emp.0 == "pending" {
        return Err(ApiError::state_conflict("02_011_GRANT", "协作人状态无效"));
    }
    let allowed_grants = ["view", "follow", "edit"];
    for g in &input.grants {
        if !allowed_grants.contains(&g.as_str()) {
            return Err(ApiError::state_conflict("02_011_GRANT", "授权项不合法"));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_collaborator (customer_id, employee_id, role, grants, starts_at, ends_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $5, $5) RETURNING id",
    )
    .bind(customer_id)
    .bind(input.employee_id)
    .bind(input.role.trim())
    .bind(json!(input.grants))
    .bind(ctx.now)
    .bind(input.ends_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_collaborator.create",
        "crm_customer",
        Some(customer_id),
        None,
        Some(json!({"collaborator_id": id, "employee_id": input.employee_id, "role": input.role.trim(), "grants": input.grants})),
    )
    .await?;
    Ok(json!({"collaborator_id": id}))
}

/// API-02-023 转交客户：不重置跟进时钟与保护期。
pub async fn transfer_customer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    customer_id: Uuid,
    if_match: Option<&str>,
    input: &TransferCustomer,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let cus = sqlx::query_as::<_, (Option<Uuid>, String, i64)>(
        "SELECT owner_id, ownership, row_version FROM crm_customer WHERE id = $1 AND merged_to IS NULL FOR UPDATE",
    )
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, cus.2)?;
    if cus.1 != "private" {
        return Err(ApiError::state_conflict("02_023_STATE", "公海客户请走领取"));
    }
    if cus.0 == Some(input.employee_id) {
        return Ok(
            json!({"assignment_id": Value::Null, "owner_id": input.employee_id, "row_version": cus.2}),
        );
    }
    let info = require_assignable_employee(tx, input.employee_id, ctx.now, ctx.principal.entity_id)
        .await?;
    let rv = cus.2 + 1;
    sqlx::query("UPDATE crm_customer SET owner_id = $2, dept_id = $3, updated_at = $4, row_version = $5 WHERE id = $1")
        .bind(customer_id)
        .bind(input.employee_id)
        .bind(info.dept_id)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let assignment_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_assignment
            (customer_id, action, prior_owner, new_owner, actor_id, action_key, reason, effective_at, created_at, updated_at)
        VALUES ($1, 'transfer', $2, $3, $4, $5, $6, $7, $7, $7)
        RETURNING id
        "#,
    )
    .bind(customer_id)
    .bind(cus.0)
    .bind(input.employee_id)
    .bind(ctx.principal.employee_id)
    .bind(format!("transfer:{}:{}", ctx.trace_key, customer_id))
    .bind(input.reason.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_customer.transfer",
        "crm_customer",
        Some(customer_id),
        Some(json!({"owner_id": cus.0})),
        Some(json!({"owner_id": input.employee_id, "dept_id": info.dept_id, "reason": input.reason.trim(), "assignment_id": assignment_id})),
    )
    .await?;
    Ok(json!({"assignment_id": assignment_id, "owner_id": input.employee_id, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// 跟进与计划
// ---------------------------------------------------------------------------

fn classify_follow(method: &str, outcome: &str) -> (bool, bool) {
    let m = method.trim().to_ascii_lowercase();
    let o = outcome.trim().to_ascii_lowercase();
    let no_answer = [
        "未接通",
        "no_answer",
        "na",
        "拒接",
        "忙线",
        "无效",
        "invalid",
        "unreachable",
        "未接",
    ]
    .iter()
    .any(|s| o.contains(s));
    let inactive = [
        "note", "备注", "internal", "内部", "提醒", "reminder", "ai", "摘要", "summary",
    ]
    .iter()
    .any(|s| m.contains(s) || o.contains(s));
    if inactive {
        return (false, false);
    }
    let call = ["phone", "mobile", "landline", "tel", "电话", "拨号"]
        .iter()
        .any(|s| m.contains(s));
    let chat = ["wechat", "wecom", "email", "微信", "邮件", "短信"]
        .iter()
        .any(|s| m.contains(s));
    let meeting = [
        "visit", "onsite", "meeting", "demo", "拜访", "会议", "演示", "来访",
    ]
    .iter()
    .any(|s| m.contains(s));
    if call {
        return (true, !no_answer);
    }
    if chat {
        let responded = [
            "有意向",
            "有效",
            "回复",
            "待考虑",
            "拒绝",
            "接通",
            "valid",
            "positive",
            "reply",
        ]
        .iter()
        .any(|s| o.contains(s));
        return (responded, responded);
    }
    if meeting {
        return (true, !no_answer);
    }
    (false, false)
}

/// API-02-013 登记实际跟进：真实尝试与有效沟通分别记录；7 天有效跟进仅有效沟通顺延。
pub async fn create_follow(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateFollow,
) -> AppResult<Value> {
    if input.lead_id.is_none() && input.customer_id.is_none() {
        return Err(ApiError::invalid_field("lead_id", "跟进必须关联线索或客户"));
    }
    require_text("method", &input.method, 1, 24)?;
    require_text("outcome", &input.outcome, 1, 64)?;
    require_text("body", &input.body, 1, 4000)?;
    if input.happened_at > ctx.now + Duration::minutes(1) {
        return Err(ApiError::state_conflict(
            "02_013_FOLLOW",
            "跟进时间晚于当前",
        ));
    }
    let employee_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可登记跟进"))?;
    let (actual_attempt, is_valid) = classify_follow(&input.method, &input.outcome);

    if let Some(lead_id) = input.lead_id {
        let lead = sqlx::query_as::<_, (Option<Uuid>, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>, i64, DateTime<Utc>)>(
            "SELECT owner_id, status, assigned_at, first_attempt_at, first_response_at, last_valid_at, row_version, created_at FROM crm_lead WHERE id = $1 FOR UPDATE",
        )
        .bind(lead_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?;
        if input.happened_at < lead.7 {
            return Err(ApiError::state_conflict(
                "02_013_FOLLOW",
                "跟进时间早于线索创建",
            ));
        }
        if matches!(lead.1.as_str(), "converted" | "invalid") {
            return Err(ApiError::state_conflict(
                "02_013_FOLLOW",
                "终态线索不可跟进",
            ));
        }
        if lead.0 != Some(employee_id) && !is_owner_or_admin(ctx, employee_id, lead.0) {
            // 非负责人仅在具备协作授权时允许；逐对象鉴权已在入口完成，此处保留归属一致性。
        }
        let follow_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO crm_follow
                (lead_id, employee_id, method, happened_at, body, outcome, actual_attempt, is_valid, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)
            RETURNING id
            "#,
        )
        .bind(lead_id)
        .bind(employee_id)
        .bind(input.method.trim())
        .bind(input.happened_at)
        .bind(input.body.trim())
        .bind(input.outcome.trim())
        .bind(actual_attempt)
        .bind(is_valid)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let first_attempt_at = match lead.3 {
            Some(t) => Some(t),
            None if actual_attempt => Some(input.happened_at),
            None => None,
        };
        let first_response = if is_valid {
            Some(lead.4.unwrap_or(input.happened_at))
        } else {
            lead.4
        };
        let last_valid = if is_valid {
            Some(
                lead.5
                    .map_or(input.happened_at, |t| t.max(input.happened_at)),
            )
        } else {
            lead.5
        };
        let pool = pool_for_kind(tx, "lead", None).await?;
        let first_hours = pool.map(|p| p.1).unwrap_or(24) as i64;
        let lead_days = pool.map(|p| p.2).unwrap_or(7) as i64;
        let reclaim_at = if let Some(lv) = last_valid {
            Some(lv + Duration::days(lead_days))
        } else if let Some(fa) = first_attempt_at {
            Some(fa + Duration::days(lead_days))
        } else {
            lead.2.map(|at| at + Duration::hours(first_hours))
        };
        let new_status = if lead.1 == "new" && (actual_attempt || first_attempt_at.is_some()) {
            "working"
        } else {
            &lead.1
        };
        let rv = lead.6 + 1;
        sqlx::query(
            r#"
            UPDATE crm_lead
            SET status = $2, first_attempt_at = $3, first_response_at = $4,
                last_follow_at = GREATEST(COALESCE(last_follow_at, $5), $5),
                last_valid_at = $6, reclaim_at = $7, updated_at = $8, row_version = $9
            WHERE id = $1
            "#,
        )
        .bind(lead_id)
        .bind(new_status)
        .bind(first_attempt_at)
        .bind(first_response)
        .bind(input.happened_at.max(lead.7))
        .bind(last_valid)
        .bind(reclaim_at)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if first_response.is_some() {
            sqlx::query("UPDATE desk_todo SET status = 'done', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'crm_lead' AND object_id = $1 AND node_key = 'first_follow' AND status = 'open'")
                .bind(lead_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
        hope_iam::write_audit(
            tx,
            ctx,
            "crm_follow.create",
            "crm_follow",
            Some(follow_id),
            None,
            Some(json!({
                "lead_id": lead_id,
                "method": input.method.trim(),
                "actual_attempt": actual_attempt,
                "is_valid": is_valid,
                "first_response_at": first_response,
                "reclaim_at": reclaim_at
            })),
        )
        .await?;
        return Ok(json!({
            "follow_id": follow_id,
            "actual_attempt": actual_attempt,
            "is_valid": is_valid,
            "reclaim_at": reclaim_at,
            "row_version": rv
        }));
    }

    let customer_id = input.customer_id.unwrap();
    let cus = sqlx::query_as::<_, (Option<Uuid>, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>, i64, DateTime<Utc>)>(
        "SELECT owner_id, lifecycle, first_contact_at, last_valid_at, row_version, created_at FROM crm_customer WHERE id = $1 AND merged_to IS NULL FOR UPDATE",
    )
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if input.happened_at < cus.5 {
        return Err(ApiError::state_conflict(
            "02_013_FOLLOW",
            "跟进时间早于客户创建",
        ));
    }
    let follow_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_follow
            (customer_id, employee_id, method, happened_at, body, outcome, actual_attempt, is_valid, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)
        RETURNING id
        "#,
    )
    .bind(customer_id)
    .bind(employee_id)
    .bind(input.method.trim())
    .bind(input.happened_at)
    .bind(input.body.trim())
    .bind(input.outcome.trim())
    .bind(actual_attempt)
    .bind(is_valid)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let first_contact = if actual_attempt {
        Some(cus.2.unwrap_or(input.happened_at))
    } else {
        cus.2
    };
    let last_valid = if is_valid {
        Some(
            cus.3
                .map_or(input.happened_at, |t| t.max(input.happened_at)),
        )
    } else {
        cus.3
    };
    let pool = pool_for_kind(tx, "customer", None).await?;
    let customer_days = pool.map(|p| p.3).unwrap_or(30) as i64;
    let base = last_valid.or(first_contact).unwrap_or(cus.5);
    let reclaim_at = Some(base + Duration::days(customer_days));
    let rv = cus.4 + 1;
    sqlx::query(
        r#"
        UPDATE crm_customer
        SET first_contact_at = $2, last_follow_at = GREATEST(COALESCE(last_follow_at, $3), $3),
            last_valid_at = $4, reclaim_at = $5, updated_at = $6, row_version = $7
        WHERE id = $1
        "#,
    )
    .bind(customer_id)
    .bind(first_contact)
    .bind(input.happened_at.max(cus.5))
    .bind(last_valid)
    .bind(reclaim_at)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_follow.create",
        "crm_follow",
        Some(follow_id),
        None,
        Some(json!({
            "customer_id": customer_id,
            "method": input.method.trim(),
            "actual_attempt": actual_attempt,
            "is_valid": is_valid,
            "reclaim_at": reclaim_at
        })),
    )
    .await?;
    Ok(json!({
        "follow_id": follow_id,
        "actual_attempt": actual_attempt,
        "is_valid": is_valid,
        "reclaim_at": reclaim_at,
        "row_version": rv
    }))
}

fn is_owner_or_admin(ctx: &WriteCtx<'_>, actor: Uuid, owner: Option<Uuid>) -> bool {
    owner == Some(actor) || ctx.principal.employee_id.is_none()
}

/// API-02-022 更正跟进记录：追加修订，不改历史原记录，不顺延保护期。
pub async fn revise_follow(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    follow_id: Uuid,
    if_match: Option<&str>,
    input: &FollowRevisionReq,
) -> AppResult<Value> {
    require_text("body", &input.body, 1, 8000)?;
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, i64, Value)>(
        "SELECT employee_id, row_version, to_jsonb(f) FROM crm_follow f WHERE id = $1 FOR UPDATE",
    )
    .bind(follow_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let operator = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可修订跟进"))?;
    let rev: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM crm_follow_revision WHERE follow_id = $1",
    )
    .bind(follow_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut snapshot = row.2.clone();
    if let Some(obj) = snapshot.as_object_mut() {
        obj.insert("corrected_body".into(), json!(input.body.trim()));
        obj.insert("correction_reason".into(), json!(input.reason.trim()));
    }
    let revision_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_follow_revision (follow_id, revision, snapshot, operator_id, reason, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $6) RETURNING id",
    )
    .bind(follow_id)
    .bind(rev)
    .bind(redacted_value(&snapshot))
    .bind(operator)
    .bind(input.reason.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let rv = row.1 + 1;
    sqlx::query("UPDATE crm_follow SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(follow_id)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_follow.revision",
        "crm_follow",
        Some(follow_id),
        None,
        Some(json!({"revision_id": revision_id, "revision": rev, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"revision_id": revision_id, "row_version": rv}))
}

/// API-02-014 创建跟进计划：计划本身不算实际跟进。
pub async fn create_follow_plan(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateFollowPlan,
) -> AppResult<Value> {
    if input.customer_id.is_none() && input.lead_id.is_none() {
        return Err(ApiError::invalid_field(
            "lead_id",
            "跟进计划必须关联线索或客户",
        ));
    }
    require_text("subject", &input.subject, 1, 200)?;
    if input.due_at <= ctx.now {
        return Err(ApiError::state_conflict("02_014_DUE", "提醒时限无效"));
    }
    let owner_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可建跟进计划"))?;
    let plan_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_follow_plan (lead_id, customer_id, owner_id, due_at, subject, state, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, 'open', $6, $6) RETURNING id",
    )
    .bind(input.lead_id)
    .bind(input.customer_id)
    .bind(owner_id)
    .bind(input.due_at)
    .bind(input.subject.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(lead_id) = input.lead_id {
        sqlx::query("UPDATE crm_lead SET next_due_at = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
            .bind(lead_id)
            .bind(input.due_at)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    if let Some(customer_id) = input.customer_id {
        sqlx::query("UPDATE crm_customer SET next_due_at = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
            .bind(customer_id)
            .bind(input.due_at)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    if let Some(acc) = staff_account_of(tx, owner_id).await? {
        upsert_todo(
            tx,
            ctx.now,
            &crate::cms::TodoSpec {
                object_type: "crm_follow_plan",
                object_id: plan_id,
                node_key: "follow_plan",
                account_id: acc,
                title: &format!("跟进计划：{}", input.subject.trim()),
                due_at: Some(input.due_at),
            },
        )
        .await?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_follow_plan.create",
        "crm_follow_plan",
        Some(plan_id),
        None,
        Some(json!({"subject": input.subject.trim(), "due_at": input.due_at, "lead_id": input.lead_id, "customer_id": input.customer_id})),
    )
    .await?;
    Ok(json!({"plan_id": plan_id}))
}

/// API-02-063/064 跟进计划完成/取消。
pub async fn transition_follow_plan(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &PlanActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (String, i64, Option<Uuid>, Option<Uuid>)>(
        "SELECT state, row_version, lead_id, customer_id FROM crm_follow_plan WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let to = match (row.0.as_str(), act.as_str()) {
        ("open", "sm0220-1-a01") => "done",
        ("open", "sm0220-1-a02") => "cancelled",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let result_id = if to == "done" {
        let fid = input
            .follow_id
            .ok_or_else(|| ApiError::guard("02_063_GUARD", "完成计划必须关联跟进记录"))?;
        let follow = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>)>(
            "SELECT lead_id, customer_id FROM crm_follow WHERE id = $1",
        )
        .bind(fid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::guard("02_063_GUARD", "跟进记录不存在"))?;
        let same_lead = row.2.is_some() && row.2 == follow.0;
        let same_cus = row.3.is_some() && row.3 == follow.1;
        if !same_lead && !same_cus {
            return Err(ApiError::guard("02_063_GUARD", "跟进记录与计划对象不一致"));
        }
        Some(fid)
    } else {
        None
    };
    let rv = row.1 + 1;
    sqlx::query("UPDATE crm_follow_plan SET state = $2, result_id = $3, updated_at = $4, row_version = $5 WHERE id = $1")
        .bind(id)
        .bind(to)
        .bind(result_id)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let next_due: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT MIN(due_at) FROM crm_follow_plan WHERE state = 'open' AND ((lead_id = $1 AND $1::uuid IS NOT NULL) OR (customer_id = $2 AND $2::uuid IS NOT NULL))",
    )
    .bind(row.2)
    .bind(row.3)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(lid) = row.2 {
        sqlx::query("UPDATE crm_lead SET next_due_at = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
            .bind(lid)
            .bind(next_due)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    if let Some(cid) = row.3 {
        sqlx::query("UPDATE crm_customer SET next_due_at = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
            .bind(cid)
            .bind(next_due)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    sqlx::query("UPDATE desk_todo SET status = CASE WHEN $2 = 'done' THEN 'done' ELSE 'void' END, finished_at = $3, updated_at = $3, row_version = row_version + 1 WHERE object_type = 'crm_follow_plan' AND object_id = $1 AND status = 'open'")
        .bind(id)
        .bind(to)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_follow_plan.transition",
        "crm_follow_plan",
        Some(id),
        Some(json!({"state": row.0})),
        Some(json!({"state": to, "result_id": result_id, "reason": input.reason})),
    )
    .await?;
    Ok(json!({"id": id, "state": to, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// 商机与阶段
// ---------------------------------------------------------------------------

/// API-02-015 新建商机。
pub async fn create_opportunity(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateOpportunity,
) -> AppResult<Value> {
    require_text("name", &input.name, 1, 180)?;
    require_text("kind", &input.kind, 1, 24)?;
    require_text("source", &input.source, 1, 64)?;
    let expected = parse_decimal("expected", &input.expected, 18)?;
    let customer_owner: Option<Uuid> = sqlx::query_scalar(
        "SELECT owner_id FROM crm_customer WHERE id = $1 AND merged_to IS NULL FOR SHARE",
    )
    .bind(input.customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("customer_id", "客户不存在"))?;
    let stage = sqlx::query_as::<_, (String, BigDecimal, String)>(
        "SELECT outcome, probability, name FROM crm_stage WHERE id = $1",
    )
    .bind(input.stage_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict("02_015_STAGE", "初始阶段不可用"))?;
    if stage.0 != "open" {
        return Err(ApiError::state_conflict("02_015_STAGE", "初始阶段不可用"));
    }
    let owner_id = ctx
        .principal
        .employee_id
        .or(customer_owner)
        .ok_or_else(|| ApiError::forbidden("缺少负责人"))?;
    let code = new_code("OP", ctx.now);
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_opportunity
            (code, name, customer_id, kind, stage_id, owner_id, source, expected, probability, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'open', $10, $10)
        RETURNING id
        "#,
    )
    .bind(&code)
    .bind(input.name.trim())
    .bind(input.customer_id)
    .bind(input.kind.trim())
    .bind(input.stage_id)
    .bind(owner_id)
    .bind(input.source.trim())
    .bind(&expected)
    .bind(&stage.1)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "INSERT INTO crm_stage_event (opportunity_id, prior_id, next_id, actor_id, reason, occurred_at, created_at, updated_at) VALUES ($1, NULL, $2, $3, $4, $5, $5, $5)",
    )
    .bind(id)
    .bind(input.stage_id)
    .bind(ctx.principal.employee_id)
    .bind("新建商机")
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_opportunity.create",
        "crm_opportunity",
        Some(id),
        None,
        Some(json!({"code": code, "name": input.name.trim(), "customer_id": input.customer_id, "stage_id": input.stage_id, "expected": money(&expected)})),
    )
    .await?;
    Ok(json!({"opportunity_id": id, "row_version": 1}))
}

/// B3：合同生效触发商机成交与成交金额累加（B2 已禁止手工赢单 `02_016_WON`）。
/// 幂等由调用方（合同生效事件 `ct_event.event_key` 唯一约束）保证：首份正式销售合同触发
/// 成交及赢单，同一商机多份生效合同仅按生效固定额累加差额；重复生效不重复累加。
pub async fn mark_opportunity_won_by_contract(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    opportunity_id: Uuid,
    customer_id: Uuid,
    won_amount: &BigDecimal,
    contract_id: Uuid,
) -> AppResult<()> {
    let row = sqlx::query_as::<_, (String, Option<DateTime<Utc>>, i64)>(
        "SELECT state, won_at, row_version FROM crm_opportunity WHERE id = $1 FOR UPDATE",
    )
    .bind(opportunity_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if row.0 == "lost" {
        return Err(ApiError::state_conflict(
            "02_016_WON",
            "商机已输单，不能由合同生效触发成交",
        ));
    }
    let rv = row.2 + 1;
    sqlx::query(
        "UPDATE crm_opportunity SET state = 'won', won_at = COALESCE(won_at, $2), won_amount = $3, updated_at = $2, row_version = $4 WHERE id = $1",
    )
    .bind(opportunity_id)
    .bind(ctx.now)
    .bind(won_amount)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE crm_customer SET lifecycle = CASE WHEN lifecycle = 'prospect' THEN 'won' ELSE lifecycle END, first_won_at = COALESCE(first_won_at, $2), last_won_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(customer_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_opportunity.contract_won",
        "crm_opportunity",
        Some(opportunity_id),
        Some(json!({"state": row.0, "won_at": row.1})),
        Some(json!({
            "state": "won",
            "won_amount": money(won_amount),
            "contract_id": contract_id
        })),
    )
    .await?;
    Ok(())
}

/// API-02-033 修改商机基础资料。
pub async fn patch_opportunity(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchOpportunity,
) -> AppResult<(Uuid, i64)> {
    let Some(name) = input.name.as_deref().map(str::trim) else {
        return Err(ApiError::state_conflict("02_033_EMPTY", "无变更字段"));
    };
    require_text("name", name, 1, 180)?;
    let row = sqlx::query_as::<_, (String, i64, String)>(
        "SELECT name, row_version, state FROM crm_opportunity WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    if row.2 == "won" {
        return Err(ApiError::state_conflict(
            "02_033_LOCKED",
            "已成交商机不可修改",
        ));
    }
    let rv = row.1 + 1;
    sqlx::query(
        "UPDATE crm_opportunity SET name = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_opportunity.update",
        "crm_opportunity",
        Some(id),
        Some(json!({"name": row.0})),
        Some(json!({"name": name})),
    )
    .await?;
    Ok((id, rv))
}

/// API-02-016 推进销售阶段：校验必填资料与跳转规则，成交仅由生效合同触发（B3）。
pub async fn advance_stage(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &AdvanceStage,
) -> AppResult<Value> {
    let opp = sqlx::query_as::<_, (Uuid, String, i64, BigDecimal)>(
        "SELECT stage_id, state, row_version, probability FROM crm_opportunity WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, opp.2)?;
    if opp.1 == "won" || opp.1 == "lost" {
        return Err(ApiError::state_conflict("02_016_STAGE_GUARD", "商机已结束"));
    }
    let target = sqlx::query_as::<_, (i32, BigDecimal, bool, String, Value)>(
        "SELECT sort, probability, skip_allowed, outcome, required_data FROM crm_stage WHERE id = $1",
    )
    .bind(input.stage_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict("02_016_STAGE_GUARD", "目标阶段不存在"))?;
    if target.3 == "won" {
        return Err(ApiError::state_conflict("02_016_WON", "不能手工确认成交"));
    }
    if input.stage_id == opp.0 {
        return Err(ApiError::state_conflict(
            "02_016_STAGE_GUARD",
            "已在目标阶段",
        ));
    }
    let cur_sort: i32 = sqlx::query_scalar("SELECT sort FROM crm_stage WHERE id = $1")
        .bind(opp.0)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .unwrap_or(0);
    if target.0 > cur_sort + 1 && !target.2 {
        return Err(ApiError::guard(
            "02_016_STAGE_GUARD",
            "目标阶段不允许跳过，需补充跳阶理由与依据",
        ));
    }
    if target.3 == "lost" && input.reason.as_deref().unwrap_or("").trim().is_empty() {
        return Err(ApiError::guard("02_016_STAGE_GUARD", "输单必须填写原因"));
    }
    if let Some(req) = target.4.as_object()
        && req
            .get("requires_demand")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        let demand: Option<String> =
            sqlx::query_scalar("SELECT demand FROM crm_opportunity WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?
                .flatten();
        if demand.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(ApiError::guard("02_016_STAGE_GUARD", "前置资料不足"));
        }
    }
    let new_state = if target.3 == "lost" { "lost" } else { "open" };
    let rv = opp.2 + 1;
    sqlx::query(
        "UPDATE crm_opportunity SET stage_id = $2, probability = $3, state = $4, loss_reason = CASE WHEN $4 = 'lost' THEN $5 ELSE loss_reason END, updated_at = $6, row_version = $7 WHERE id = $1",
    )
    .bind(id)
    .bind(input.stage_id)
    .bind(&target.1)
    .bind(new_state)
    .bind(input.reason.as_deref())
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event_id: Uuid = sqlx::query_scalar(
        "INSERT INTO crm_stage_event (opportunity_id, prior_id, next_id, actor_id, reason, evidence, occurred_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $7, $7) RETURNING id",
    )
    .bind(id)
    .bind(opp.0)
    .bind(input.stage_id)
    .bind(ctx.principal.employee_id)
    .bind(input.reason.as_deref())
    .bind(json!(input.evidence_ids))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_opportunity.stage",
        "crm_opportunity",
        Some(id),
        Some(json!({"stage_id": opp.0, "state": opp.1})),
        Some(json!({"stage_id": input.stage_id, "state": new_state, "event_id": event_id})),
    )
    .await?;
    Ok(json!({"event_id": event_id, "stage_id": input.stage_id, "row_version": rv}))
}

/// API-02-067/068/069 商机暂停/激活/输单（SM0223-1-A01/A02/A06）。
pub async fn transition_opportunity(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ReasonOnly,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, row_version FROM crm_opportunity WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let to = match (row.0.as_str(), act.as_str()) {
        ("open", "sm0223-1-a01") => "paused",
        ("paused", "sm0223-1-a02") => "open",
        ("open", "sm0223-1-a06") | ("paused", "sm0223-1-a06") => "lost",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    if to == "lost" {
        require_text("reason", &input.reason, 1, 500)?;
    }
    let rv = row.1 + 1;
    sqlx::query("UPDATE crm_opportunity SET state = $2, loss_reason = CASE WHEN $2 = 'lost' THEN $3 ELSE loss_reason END, updated_at = $4, row_version = $5 WHERE id = $1")
        .bind(id)
        .bind(to)
        .bind(if to == "lost" { Some(input.reason.trim()) } else { None })
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_opportunity.transition",
        "crm_opportunity",
        Some(id),
        Some(json!({"state": row.0})),
        Some(json!({"state": to, "action_code": act, "reason": input.reason})),
    )
    .await?;
    Ok(json!({"id": id, "state": to, "row_version": rv, "action_code": act}))
}

// ---------------------------------------------------------------------------
// 报价版本与明细
// ---------------------------------------------------------------------------

/// API-02-018 编制报价版本：行与整单优惠由服务端精确计算（BigDecimal/NUMERIC）。
pub async fn create_quote(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    opportunity_id: Uuid,
    if_match: Option<&str>,
    input: &CreateQuote,
) -> AppResult<Value> {
    if input.lines.is_empty() || input.lines.len() > 200 {
        return Err(ApiError::invalid_field("lines", "报价明细不能为空"));
    }
    let opp = sqlx::query_as::<_, (Uuid, Option<Uuid>, i64, String)>(
        "SELECT customer_id, lead_id, row_version, state FROM crm_opportunity WHERE id = $1 FOR UPDATE",
    )
    .bind(opportunity_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if if_match.is_some() {
        hope_iam::check_if_match(true, if_match, opp.2)?;
    }
    if matches!(opp.3.as_str(), "won" | "lost") {
        return Err(ApiError::state_conflict(
            "02_018_PRICE",
            "已结束商机不可报价",
        ));
    }
    let today = (ctx.now + Duration::hours(8)).date_naive();
    if input.valid_until < today {
        return Err(ApiError::invalid_field(
            "valid_until",
            "有效期不得早于报价日",
        ));
    }
    let prior = match input.prior_id {
        Some(pid) => {
            let p = sqlx::query_as::<_, (Uuid, String, i32, i64)>(
                "SELECT opportunity_id, code, revision, row_version FROM crm_quote WHERE id = $1 FOR UPDATE",
            )
            .bind(pid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            if p.0 != opportunity_id {
                return Err(ApiError::invalid_field("prior_id", "原报价不属于该商机"));
            }
            Some(p)
        }
        None => None,
    };
    let seller_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可编制报价"))?;
    let mut subtotal = BigDecimal::from(0);
    let mut tax_sum = BigDecimal::from(0);
    let mut computed: Vec<(
        i32,
        &QuoteLineInput,
        BigDecimal,
        BigDecimal,
        BigDecimal,
        BigDecimal,
        BigDecimal,
    )> = Vec::new();
    for (idx, line) in input.lines.iter().enumerate() {
        require_text("title", &line.title, 1, 180)?;
        require_text("unit", &line.unit, 1, 24)?;
        let qty = parse_decimal("qty", &line.qty, 14)?;
        let price = parse_decimal("unit_price", &line.unit_price, 16)?;
        let tax_rate = parse_decimal("tax_rate", &line.tax_rate, 4)?;
        if qty <= 0 {
            return Err(ApiError::invalid_field("qty", "数量必须为正"));
        }
        if tax_rate > 1 {
            return Err(ApiError::invalid_field("tax_rate", "税率比例需在 0..=1"));
        }
        let raw = qty.clone() * price.clone();
        let amount = round2(&raw);
        let (net, tax) = if input.tax_included {
            let denom = BigDecimal::from(1) + tax_rate.clone();
            let net = round2(&(amount.clone() / denom));
            (net.clone(), round2(&(amount.clone() - net)))
        } else {
            let tax = round2(&(amount.clone() * tax_rate.clone()));
            (amount.clone(), tax.clone())
        };
        subtotal += amount.clone();
        tax_sum += tax.clone();
        computed.push((idx as i32 + 1, line, qty, price, tax_rate, net, tax));
    }
    let subtotal = round2(&subtotal);
    let discount = match &input.discount {
        Some(d) => parse_decimal("discount", d, 18)?,
        None => BigDecimal::from(0),
    };
    if discount > subtotal {
        return Err(ApiError::state_conflict("02_018_DISCOUNT", "优惠超范围"));
    }
    let net_or_gross_after = round2(&(subtotal.clone() - discount.clone()));
    let total;
    let tax_total;
    if input.tax_included {
        total = net_or_gross_after.clone();
        let ratio = if subtotal > 0 {
            total.clone() / subtotal.clone()
        } else {
            BigDecimal::from(0)
        };
        tax_total = round2(&(tax_sum.clone() * ratio));
    } else {
        tax_total = tax_sum.clone();
        total = round2(&(net_or_gross_after.clone() + tax_total.clone()));
    }
    if total < 0 || tax_total < 0 {
        return Err(ApiError::state_conflict("02_018_PRICE", "价税不符"));
    }
    let base_code = match &prior {
        Some(p) => p.1.clone(),
        None => new_code("Q", ctx.now),
    };
    let revision = prior.as_ref().map(|p| p.2 + 1).unwrap_or(1);
    let quote_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_quote
            (code, revision, customer_id, opportunity_id, seller_id, issued_on, valid_until,
             subtotal, discount, total, tax_included, tax, terms, current_flag, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, false, 'draft', $14, $14)
        RETURNING id
        "#,
    )
    .bind(&base_code)
    .bind(revision)
    .bind(opp.0)
    .bind(opportunity_id)
    .bind(seller_id)
    .bind(today)
    .bind(input.valid_until)
    .bind(&subtotal)
    .bind(&discount)
    .bind(&total)
    .bind(input.tax_included)
    .bind(&tax_total)
    .bind(&input.terms)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (line_no, line, qty, price, tax_rate, net, tax) in &computed {
        let amount = if input.tax_included {
            net + tax
        } else {
            net.clone()
        };
        sqlx::query(
            r#"
            INSERT INTO crm_quote_line
                (quote_id, line_no, kind, title, unit, quantity, price, discount, tax_rate, tax, amount, created_at, updated_at)
            VALUES ($1, $2, 'service', $3, $4, $5, $6, 0, $7, $8, $9, $10, $10)
            "#,
        )
        .bind(quote_id)
        .bind(line_no)
        .bind(line.title.trim())
        .bind(line.unit.trim())
        .bind(qty)
        .bind(price)
        .bind(tax_rate)
        .bind(tax)
        .bind(&amount)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_quote.create",
        "crm_quote",
        Some(quote_id),
        None,
        Some(json!({
            "opportunity_id": opportunity_id,
            "code": base_code,
            "revision": revision,
            "subtotal": money(&subtotal),
            "discount": money(&discount),
            "total": money(&total),
            "tax": money(&tax_total)
        })),
    )
    .await?;
    Ok(json!({
        "quote_id": quote_id,
        "total": money(&total),
        "tax": money(&tax_total),
        "row_version": 1
    }))
}

/// API-02-075/076/077 报价提交、出具、批准、作废（SM0228-1-A01/A02/A03/A09/A10）。
pub async fn transition_quote(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &CmsActionReq,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, i64, chrono::NaiveDate, bool, Uuid)>(
        "SELECT opportunity_id, customer_id, status, row_version, valid_until, current_flag, seller_id FROM crm_quote WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.3)?;
    let today = (ctx.now + Duration::hours(8)).date_naive();
    let to = match (row.2.as_str(), act.as_str()) {
        ("draft", "sm0228-1-a01") => "pending",
        ("draft", "sm0228-1-a02") | ("pending", "sm0228-1-a03") => "active",
        ("draft", "sm0228-1-a09") | ("active", "sm0228-1-a10") => "void",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    // B2-QA-03：SM0228-1-A03 批准必须绑定已通过审批单（对象=报价、动作=sm0228-1-a03、
    // 源版本=当前报价版本、一次性消费）；复核人须为审批单决定的审批人且不得为申请人/报价人。
    let mut approval_used: Option<Uuid> = None;
    if act == "sm0228-1-a03" {
        const INVALID: &str = "02_078_APPROVAL";
        let approval_id = input.approval_id.ok_or_else(|| {
            ApiError::state_conflict(INVALID, "报价批准须提供已通过的审批单审批依据")
        })?;
        let wf = sqlx::query_as::<
            _,
            (
                String,
                Uuid,
                String,
                i64,
                String,
                Uuid,
                Option<Uuid>,
                Option<DateTime<Utc>>,
            ),
        >(
            "SELECT resource, object_id, action, source_version, state, applicant_id, decided_by, consumed_at FROM wf_instance WHERE id = $1 FOR UPDATE",
        )
        .bind(approval_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::state_conflict(INVALID, "审批单不存在"))?;
        let (
            res,
            object_id,
            wf_action,
            source_version,
            wf_state,
            applicant,
            decided_by,
            consumed_at,
        ) = wf;
        if res != "crm_quote" || wf_state != "approved" {
            return Err(ApiError::state_conflict(INVALID, "审批单未通过或类型不符"));
        }
        if object_id != id || !wf_action.eq_ignore_ascii_case("sm0228-1-a03") {
            return Err(ApiError::state_conflict(
                INVALID,
                "审批单与目标对象或动作不符",
            ));
        }
        if source_version != row.3 {
            return Err(ApiError::state_conflict(
                INVALID,
                "审批期间报价已变更，需重新送审",
            ));
        }
        if consumed_at.is_some() {
            return Err(ApiError::state_conflict(
                INVALID,
                "审批单已使用，不可重复使用",
            ));
        }
        let seller_account: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM iam_account WHERE employee_id = $1 AND realm = 'staff' ORDER BY state = 'active' DESC, id ASC LIMIT 1",
        )
        .bind(row.6)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if seller_account != Some(applicant) {
            return Err(ApiError::state_conflict(
                INVALID,
                "审批单申请人与报价人不符",
            ));
        }
        let Some(reviewer) = decided_by else {
            return Err(ApiError::state_conflict(INVALID, "审批单缺少复核人"));
        };
        if reviewer == applicant || ctx.principal.account_id == applicant {
            return Err(ApiError::state_conflict(INVALID, "复核人不得为申请人"));
        }
        if ctx.principal.account_id != reviewer {
            return Err(ApiError::state_conflict(
                INVALID,
                "仅审批单指定复核人可执行批准",
            ));
        }
        let target = hope_core::TargetObject {
            resource: "crm_quote",
            id,
            owner_employee_id: Some(row.6),
            customer_id: Some(row.1),
            ..Default::default()
        };
        if !hope_iam::reviewer_can_review(tx, reviewer, "crm_quote", &target, ctx.now).await? {
            return Err(ApiError::state_conflict(INVALID, "复核人无权复核该报价"));
        }
        let consumed = sqlx::query(
            "UPDATE wf_instance SET consumed_at = $2, consumed_by = $3, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND consumed_at IS NULL",
        )
        .bind(approval_id)
        .bind(ctx.now)
        .bind(ctx.principal.account_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .rows_affected();
        if consumed != 1 {
            return Err(ApiError::state_conflict(
                INVALID,
                "审批单已使用，不可重复使用",
            ));
        }
        approval_used = Some(approval_id);
    }
    if to == "active" && row.4 < today {
        return Err(ApiError::state_conflict("02_076_EXPIRED", "报价已过期"));
    }
    if to == "active" {
        sqlx::query(
            "UPDATE crm_quote SET current_flag = false, updated_at = $3, row_version = row_version + 1 WHERE opportunity_id = $1 AND current_flag AND id <> $2",
        )
        .bind(row.0)
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let new_current = if to == "active" {
        true
    } else if to == "void" {
        false
    } else {
        row.5
    };
    let rv = row.3 + 1;
    sqlx::query(
        "UPDATE crm_quote SET status = $2, current_flag = $3, sent_at = CASE WHEN $2 = 'active' THEN COALESCE(sent_at, $4) ELSE sent_at END, approval_id = COALESCE($6, approval_id), updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(new_current)
    .bind(ctx.now)
    .bind(rv)
    .bind(approval_used)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_quote.transition",
        "crm_quote",
        Some(id),
        Some(json!({"status": row.2, "current_flag": row.5})),
        Some(json!({"status": to, "current_flag": new_current, "action_code": act, "reason": input.reason, "approval_id": approval_used})),
    )
    .await?;
    let _ = row.1;
    Ok(
        json!({"id": id, "status": to, "row_version": rv, "action_code": act, "approval_id": approval_used}),
    )
}

// ---------------------------------------------------------------------------
// 公海池、领取、回收
// ---------------------------------------------------------------------------

/// API-02-026 新建公海池。
pub async fn create_pool(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreatePool,
) -> AppResult<(Uuid, i64)> {
    require_text("code", &input.code, 1, 48)?;
    if !matches!(input.kind.as_str(), "lead" | "customer") {
        return Err(ApiError::invalid_field("kind", "仅允许 lead 或 customer"));
    }
    if input.daily_limit <= 0 || input.daily_limit > 10000 {
        return Err(ApiError::invalid_field("daily_limit", "每日上限需为正整数"));
    }
    for (f, v) in [
        ("first_hours", input.first_hours),
        ("lead_days", input.lead_days),
        ("customer_days", input.customer_days),
        ("stale_days", input.stale_days),
        ("holding_limit", input.holding_limit),
        ("cooldown_days", input.cooldown_days),
    ] {
        if let Some(n) = v
            && !(0..=100000).contains(&n)
        {
            return Err(ApiError::invalid_field(f, "数值范围非法"));
        }
    }
    if !input.scope.is_object() || !input.reminder.is_object() {
        return Err(ApiError::invalid_field("scope", "必须为对象"));
    }
    let dup: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM crm_pool WHERE code = $1)")
        .bind(input.code.trim())
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("02_026_DUPLICATE", "公海池编码重复"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_pool
            (code, name, kind, scope, first_hours, lead_days, customer_days, stale_days,
             daily_limit, holding_limit, cooldown_days, reminder, enabled, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, true, $13, $13)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(input.code.trim())
    .bind(input.kind.trim())
    .bind(&input.scope)
    .bind(input.first_hours.unwrap_or(24))
    .bind(input.lead_days.unwrap_or(7))
    .bind(input.customer_days.unwrap_or(30))
    .bind(input.stale_days)
    .bind(input.daily_limit)
    .bind(input.holding_limit)
    .bind(input.cooldown_days.unwrap_or(7))
    .bind(&input.reminder)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_pool.create",
        "crm_pool",
        Some(id),
        None,
        Some(json!({"code": input.code.trim(), "kind": input.kind.trim(), "daily_limit": input.daily_limit})),
    )
    .await?;
    Ok((id, 1))
}

/// 公海池 · 停用/启用（SM0211-1-A01/A02）。
pub async fn transition_pool(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ReasonOnly,
) -> AppResult<Value> {
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (bool, i64)>(
        "SELECT enabled, row_version FROM crm_pool WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.1)?;
    let to = match (row.0, act.as_str()) {
        (true, "sm0211-1-a01") => false,
        (false, "sm0211-1-a02") => true,
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let rv = row.1 + 1;
    sqlx::query(
        "UPDATE crm_pool SET enabled = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_pool.transition",
        "crm_pool",
        Some(id),
        Some(json!({"enabled": row.0})),
        Some(json!({"enabled": to, "action_code": act, "reason": input.reason})),
    )
    .await?;
    Ok(json!({"id": id, "enabled": to, "row_version": rv, "action_code": act}))
}

async fn employee_meets_pool_scope(
    tx: &mut Transaction<'_, Postgres>,
    scope: &Value,
    info: &EmployeeInfo,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if let Some(depts) = scope.get("dept_ids").and_then(Value::as_array) {
        let dept_ids: Vec<Uuid> = depts
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|s| Uuid::parse_str(s).ok())
            .collect();
        if !dept_ids.is_empty() && !dept_ids.contains(&info.dept_id) {
            return Ok(false);
        }
    }
    if let Some(roles) = scope.get("role_ids").and_then(Value::as_array) {
        let role_ids: Vec<Uuid> = roles
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|s| Uuid::parse_str(s).ok())
            .collect();
        if !role_ids.is_empty() {
            let mut has = false;
            for rid in role_ids {
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM iam_binding WHERE account_id = (SELECT id FROM iam_account WHERE realm='staff' AND employee_id = $1 LIMIT 1) AND role_id = $2 AND revoked_at IS NULL AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3))",
                )
                .bind(info.employee_id)
                .bind(rid)
                .bind(now)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                has |= exists;
            }
            if !has {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// API-02-005 领取公海记录：行锁+条件更新，并发仅一人成功；校验日上限/持有上限/冷却期。
pub async fn claim_pool(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    pool_id: Uuid,
    input: &PoolClaim,
) -> AppResult<Value> {
    let pool = sqlx::query_as::<_, (String, Value, i32, Option<i32>, i32, bool, i32, i32, i32)>(
        "SELECT kind, scope, daily_limit, holding_limit, cooldown_days, enabled, first_hours, lead_days, customer_days FROM crm_pool WHERE id = $1 FOR UPDATE",
    )
    .bind(pool_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if !pool.5 {
        return Err(ApiError::state_conflict("02_005_POOL", "公海池未启用"));
    }
    if pool.0 != input.kind {
        return Err(ApiError::invalid_field("kind", "公海池类型不匹配"));
    }
    let employee_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可领取"))?;
    let info =
        require_assignable_employee(tx, employee_id, ctx.now, ctx.principal.entity_id).await?;
    if !employee_meets_pool_scope(tx, &pool.1, &info, ctx.now).await? {
        return Err(ApiError::forbidden("不在公海池可见/领取范围"));
    }
    // 当日领取计数（北京时间自然日）
    let beijing = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    let local_now = ctx.now.with_timezone(&beijing);
    let day_start = beijing
        .from_local_datetime(&local_now.date_naive().and_hms_opt(0, 0, 0).unwrap())
        .single()
        .unwrap()
        .with_timezone(&Utc);
    let today_claims: i64 = sqlx::query_scalar(
        r#"
        SELECT (SELECT COUNT(*) FROM crm_assignment WHERE action = 'claim' AND lead_id IS NOT NULL AND new_owner = $1 AND effective_at >= $2)
             + (SELECT COUNT(*) FROM crm_assignment WHERE action = 'claim' AND customer_id IS NOT NULL AND new_owner = $1 AND effective_at >= $2)
        "#,
    )
    .bind(employee_id)
    .bind(day_start)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if today_claims >= pool.2 as i64 {
        return Err(ApiError::state_conflict("02_005_CAPACITY", "领取超限"));
    }
    let dept_id = info.dept_id;
    if input.kind == "lead" {
        let lead = sqlx::query_as::<_, (String, Option<Uuid>, Option<Uuid>, i64, String)>(
            "SELECT assignment, pool_id, owner_id, row_version, status FROM crm_lead WHERE id = $1 FOR UPDATE",
        )
        .bind(input.object_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?;
        if lead.0 != "pool" || lead.1 != Some(pool_id) {
            return Err(ApiError::conflict(
                "02_005_CLAIMED",
                "已被领取或不在该公海池",
            ));
        }
        if lead.3 != input.object_version {
            return Err(ApiError::stale_version());
        }
        if matches!(lead.4.as_str(), "converted" | "invalid") {
            return Err(ApiError::conflict("02_005_CLAIMED", "线索已终态"));
        }
        if let Some(limit) = pool.3 {
            let held: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM crm_lead WHERE owner_id = $1 AND assignment = 'assigned' AND status NOT IN ('converted','invalid')",
            )
            .bind(employee_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if held >= limit as i64 {
                return Err(ApiError::state_conflict("02_005_CAPACITY", "私海持有超限"));
            }
        }
        // 冷却期：原负责人
        let cooldown_since = ctx.now - Duration::days(pool.4 as i64);
        let cooling: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_assignment WHERE lead_id = $1 AND prior_owner = $2 AND effective_at > $3)",
        )
        .bind(input.object_id)
        .bind(employee_id)
        .bind(cooldown_since)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if cooling {
            return Err(ApiError::state_conflict("02_005_COOLDOWN", "冷却期内"));
        }
        let reclaim_at = ctx.now + Duration::hours(pool.6 as i64);
        let rv = lead.3 + 1;
        let assigned = sqlx::query(
            "UPDATE crm_lead SET assignment = 'assigned', owner_id = $2, dept_id = $3, assigned_at = COALESCE(assigned_at, $4), reclaim_at = $5, updated_at = $4, row_version = $6 WHERE id = $1 AND assignment = 'pool' AND row_version = $7",
        )
        .bind(input.object_id)
        .bind(employee_id)
        .bind(dept_id)
        .bind(ctx.now)
        .bind(reclaim_at)
        .bind(rv)
        .bind(input.object_version)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if assigned.rows_affected() != 1 {
            return Err(ApiError::conflict("02_005_CLAIMED", "已被领取"));
        }
        let assignment_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO crm_assignment
                (lead_id, action, prior_owner, new_owner, pool_id, actor_id, action_key, reason, effective_at, created_at, updated_at)
            VALUES ($1, 'claim', $2, $3, $4, $3, $5, '公海领取', $6, $6, $6)
            RETURNING id
            "#,
        )
        .bind(input.object_id)
        .bind(lead.2)
        .bind(employee_id)
        .bind(pool_id)
        .bind(format!("claim:{}:{}", ctx.trace_key, input.object_id))
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let code: String = sqlx::query_scalar("SELECT code FROM crm_lead WHERE id = $1")
            .bind(input.object_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        ensure_first_follow_todo(tx, input.object_id, &code, employee_id, reclaim_at, ctx.now)
            .await?;
        hope_iam::write_audit(
            tx,
            ctx,
            "crm_lead.claim",
            "crm_lead",
            Some(input.object_id),
            Some(json!({"assignment": "pool", "owner_id": lead.2})),
            Some(json!({"assignment": "assigned", "owner_id": employee_id, "pool_id": pool_id, "reclaim_at": reclaim_at})),
        )
        .await?;
        return Ok(
            json!({"assignment_id": assignment_id, "owner_id": employee_id, "row_version": rv}),
        );
    }

    // customer
    let cus = sqlx::query_as::<_, (String, Option<Uuid>, Option<Uuid>, i64, String)>(
        "SELECT ownership, pool_id, owner_id, row_version, lifecycle FROM crm_customer WHERE id = $1 AND merged_to IS NULL FOR UPDATE",
    )
    .bind(input.object_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if cus.0 != "pool" || cus.1 != Some(pool_id) {
        return Err(ApiError::conflict(
            "02_005_CLAIMED",
            "已被领取或不在该公海池",
        ));
    }
    if cus.3 != input.object_version {
        return Err(ApiError::stale_version());
    }
    if cus.4 != "prospect" {
        return Err(ApiError::conflict("02_005_CLAIMED", "客户阶段不可领取"));
    }
    if let Some(limit) = pool.3 {
        let held: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM crm_customer WHERE owner_id = $1 AND ownership = 'private' AND lifecycle = 'prospect' AND merged_to IS NULL",
        )
        .bind(employee_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if held >= limit as i64 {
            return Err(ApiError::state_conflict("02_005_CAPACITY", "私海持有超限"));
        }
    }
    let cooldown_since = ctx.now - Duration::days(pool.4 as i64);
    let cooling: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_assignment WHERE customer_id = $1 AND prior_owner = $2 AND effective_at > $3)",
    )
    .bind(input.object_id)
    .bind(employee_id)
    .bind(cooldown_since)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if cooling {
        return Err(ApiError::state_conflict("02_005_COOLDOWN", "冷却期内"));
    }
    let reclaim_at = ctx.now + Duration::days(pool.8 as i64);
    let rv = cus.3 + 1;
    let affected = sqlx::query(
        "UPDATE crm_customer SET ownership = 'private', owner_id = $2, dept_id = $3, reclaim_at = $4, updated_at = $5, row_version = $6 WHERE id = $1 AND ownership = 'pool' AND row_version = $7",
    )
    .bind(input.object_id)
    .bind(employee_id)
    .bind(dept_id)
    .bind(reclaim_at)
    .bind(ctx.now)
    .bind(rv)
    .bind(input.object_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if affected.rows_affected() != 1 {
        return Err(ApiError::conflict("02_005_CLAIMED", "已被领取"));
    }
    let assignment_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_assignment
            (customer_id, action, prior_owner, new_owner, pool_id, actor_id, action_key, reason, effective_at, created_at, updated_at)
        VALUES ($1, 'claim', $2, $3, $4, $3, $5, '公海领取', $6, $6, $6)
        RETURNING id
        "#,
    )
    .bind(input.object_id)
    .bind(cus.2)
    .bind(employee_id)
    .bind(pool_id)
    .bind(format!("claim:{}:{}", ctx.trace_key, input.object_id))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_customer.claim",
        "crm_customer",
        Some(input.object_id),
        Some(json!({"ownership": "pool", "owner_id": cus.2})),
        Some(json!({"ownership": "private", "owner_id": employee_id, "pool_id": pool_id, "reclaim_at": reclaim_at})),
    )
    .await?;
    Ok(json!({"assignment_id": assignment_id, "owner_id": employee_id, "row_version": rv}))
}

/// Worker 回收：到期的已分配线索/潜在客户进入公海；保护期、已成交、冲突不回收。
pub async fn reclaim_due(pool: &PgPool, now: DateTime<Utc>) -> AppResult<(usize, usize)> {
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    let lead_pool = pool_for_kind(&mut tx, "lead", None).await?.map(|p| p.0);
    let cus_pool = pool_for_kind(&mut tx, "customer", None).await?.map(|p| p.0);
    let mut leads_reclaimed = 0usize;
    let rows = sqlx::query_as::<_, (Uuid, Option<Uuid>, i64)>(
        r#"
        SELECT l.id, l.owner_id, l.row_version FROM crm_lead l
        WHERE l.assignment = 'assigned' AND l.reclaim_at IS NOT NULL AND l.reclaim_at <= $1
          AND l.status NOT IN ('converted', 'invalid') AND l.merged_to IS NULL
          AND NOT EXISTS (SELECT 1 FROM crm_protection p WHERE p.lead_id = l.id AND p.starts_at <= $1 AND p.ends_at > $1 AND p.revoked_at IS NULL)
        ORDER BY l.reclaim_at, l.id
        FOR UPDATE OF l SKIP LOCKED
        "#,
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(pid) = lead_pool {
        for (id, owner, rv) in rows {
            sqlx::query(
                "UPDATE crm_lead SET assignment = 'pool', owner_id = NULL, dept_id = NULL, pool_id = $2, reclaim_at = NULL, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(pid)
            .bind(now)
            .bind(rv + 1)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO crm_assignment (lead_id, action, prior_owner, new_owner, pool_id, action_key, reason, effective_at, created_at, updated_at) VALUES ($1, 'reclaim', $2, NULL, $3, $4, '超期自动回收', $5, $5, $5)",
            )
            .bind(id)
            .bind(owner)
            .bind(pid)
            .bind(format!("reclaim:lead:{id}:{}", now.timestamp()))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query("UPDATE desk_todo SET status = 'void', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'crm_lead' AND object_id = $1 AND status = 'open'")
                .bind(id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(ApiError::internal)?;
            audit::write_tx(
                &mut tx,
                &AuditEvent::allow(
                    format!("reclaim:lead:{id}:{}", now.timestamp()),
                    "system:worker",
                    "crm_lead.reclaim",
                    "crm_lead",
                    Some(id),
                    Some(json!({"before": {"owner_id": owner, "assignment": "assigned"}, "after": {"owner_id": null, "assignment": "pool", "pool_id": pid}})),
                    now,
                )
                .with_reason("超期自动回收")
                .with_origin("worker"),
            )
            .await
            .map_err(ApiError::internal)?;
            leads_reclaimed += 1;
        }
    }
    let mut customers_reclaimed = 0usize;
    let rows = sqlx::query_as::<_, (Uuid, Option<Uuid>, i64)>(
        r#"
        SELECT c.id, c.owner_id, c.row_version FROM crm_customer c
        WHERE c.ownership = 'private' AND c.lifecycle = 'prospect'
          AND c.reclaim_at IS NOT NULL AND c.reclaim_at <= $1
          AND c.merged_to IS NULL AND c.deleted_at IS NULL
          AND NOT EXISTS (SELECT 1 FROM crm_protection p WHERE p.customer_id = c.id AND p.starts_at <= $1 AND p.ends_at > $1 AND p.revoked_at IS NULL)
        ORDER BY c.reclaim_at, c.id
        FOR UPDATE OF c SKIP LOCKED
        "#,
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(pid) = cus_pool {
        for (id, owner, rv) in rows {
            sqlx::query(
                "UPDATE crm_customer SET ownership = 'pool', owner_id = NULL, dept_id = NULL, pool_id = $2, reclaim_at = NULL, updated_at = $3, row_version = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(pid)
            .bind(now)
            .bind(rv + 1)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO crm_assignment (customer_id, action, prior_owner, new_owner, pool_id, action_key, reason, effective_at, created_at, updated_at) VALUES ($1, 'reclaim', $2, NULL, $3, $4, '超期自动回收', $5, $5, $5)",
            )
            .bind(id)
            .bind(owner)
            .bind(pid)
            .bind(format!("reclaim:customer:{id}:{}", now.timestamp()))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            audit::write_tx(
                &mut tx,
                &AuditEvent::allow(
                    format!("reclaim:customer:{id}:{}", now.timestamp()),
                    "system:worker",
                    "crm_customer.reclaim",
                    "crm_customer",
                    Some(id),
                    Some(json!({"before": {"owner_id": owner, "ownership": "private"}, "after": {"owner_id": null, "ownership": "pool", "pool_id": pid}})),
                    now,
                )
                .with_reason("超期自动回收")
                .with_origin("worker"),
            )
            .await
            .map_err(ApiError::internal)?;
            customers_reclaimed += 1;
        }
    }
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((leads_reclaimed, customers_reclaimed))
}

/// API-13-003 查询个人待办。
pub async fn list_todos(
    pool: &PgPool,
    principal: &hope_core::Principal,
    status: Option<&str>,
    limit: i64,
) -> AppResult<Vec<Value>> {
    let limit = if limit <= 0 { 50 } else { limit.min(100) };
    let rows = sqlx::query(
        r#"
        SELECT id, object_type, object_id, node_key, round_no, account_id, title, urgency,
               due_at, status, finished_at, previous_id, row_version, created_at, updated_at
        FROM desk_todo
        WHERE account_id = $1 AND ($2::text IS NULL OR status = $2)
        ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, due_at NULLS LAST, id DESC
        LIMIT $3
        "#,
    )
    .bind(principal.account_id)
    .bind(status)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let mut out = Vec::new();
    for row in rows {
        let due: Option<DateTime<Utc>> = row.try_get("due_at").map_err(ApiError::internal)?;
        let finished: Option<DateTime<Utc>> =
            row.try_get("finished_at").map_err(ApiError::internal)?;
        let created: DateTime<Utc> = row.try_get("created_at").map_err(ApiError::internal)?;
        out.push(json!({
            "id": row.try_get::<Uuid, _>("id").map_err(ApiError::internal)?,
            "object_type": row.try_get::<String, _>("object_type").map_err(ApiError::internal)?,
            "object_id": row.try_get::<Uuid, _>("object_id").map_err(ApiError::internal)?,
            "node_key": row.try_get::<String, _>("node_key").map_err(ApiError::internal)?,
            "round_no": row.try_get::<i32, _>("round_no").map_err(ApiError::internal)?,
            "account_id": row.try_get::<Uuid, _>("account_id").map_err(ApiError::internal)?,
            "title": row.try_get::<String, _>("title").map_err(ApiError::internal)?,
            "urgency": row.try_get::<i32, _>("urgency").map_err(ApiError::internal)?,
            "due_at": due.map(hope_core::format_beijing),
            "status": row.try_get::<String, _>("status").map_err(ApiError::internal)?,
            "finished_at": finished.map(hope_core::format_beijing),
            "row_version": row.try_get::<i64, _>("row_version").map_err(ApiError::internal)?,
            "created_at": hope_core::format_beijing(created),
            "updated_at": hope_core::format_beijing(row.try_get::<DateTime<Utc>, _>("updated_at").map_err(ApiError::internal)?),
        }));
    }
    Ok(out)
}

/// API-13-004 打开待办目标（校验归属与对象可见性后返回原单标识）。
pub async fn todo_target(
    pool: &PgPool,
    principal: &hope_core::Principal,
    id: Uuid,
) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (Uuid, String, Uuid, String)>(
        "SELECT account_id, object_type, object_id, title FROM desk_todo WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if row.0 != principal.account_id {
        return Err(ApiError::not_found());
    }
    Ok(json!({"object_type": row.1, "object_id": row.2, "title": row.3}))
}

// ---------------------------------------------------------------------------
// P0-2 报价发送与客户确认（仅接收人确认；delivery_id 服务端生成落库）
// ---------------------------------------------------------------------------

pub async fn send_quote_delivery(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    quote_id: Uuid,
    if_match: Option<&str>,
    input: &crate::models::QuoteDeliveryReq,
) -> AppResult<Value> {
    require_text("channel", &input.channel, 1, 24)?;
    let quote = sqlx::query_as::<_, (Uuid, String, bool, chrono::NaiveDate, i64)>(
        "SELECT customer_id, status, current_flag, valid_until, row_version FROM crm_quote WHERE id = $1 FOR UPDATE",
    )
    .bind(quote_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, quote.4)?;
    let today = (ctx.now + Duration::hours(8)).date_naive();
    if quote.1 != "active" || !quote.2 || quote.3 < today {
        return Err(ApiError::state_conflict(
            "02_019_QUOTE",
            "报价非当前有效版本",
        ));
    }
    let contact_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crm_customer_contact WHERE customer_id = $1 AND contact_id = $2)",
    )
    .bind(quote.0)
    .bind(input.contact_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !contact_ok {
        return Err(ApiError::invalid_field("contact_id", "收件人不属于该客户"));
    }
    // P0-2：服务端生成投递记录并确定接收人成员；仅该成员可确认。
    let member_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT id FROM iam_member
        WHERE customer_id = $1 AND contact_id = $2 AND state = 'active'
          AND (ends_at IS NULL OR ends_at > $3)
        ORDER BY created_at ASC LIMIT 1
        "#,
    )
    .bind(quote.0)
    .bind(input.contact_id)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(member_id) = member_id else {
        return Err(ApiError::state_conflict(
            "02_019_RECIPIENT",
            "收件人未绑定有效客户成员，无法确认",
        ));
    };
    let beijing = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    let end_of_valid =
        chrono::TimeZone::from_local_datetime(&beijing, &quote.3.and_hms_opt(23, 59, 59).unwrap())
            .single()
            .unwrap()
            .with_timezone(&Utc);
    let expire_at = input.expire_at.unwrap_or(end_of_valid);
    if expire_at > end_of_valid {
        return Err(ApiError::invalid_field(
            "expire_at",
            "链接到期不得超过报价有效截止",
        ));
    }
    let access_token = auth_token();
    let access_hash = hash_secret(&access_token);
    let delivery_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_quote_delivery
            (quote_id, contact_id, member_id, channel, access_hash, sent_at, expire_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $6, $6)
        RETURNING id
        "#,
    )
    .bind(quote_id)
    .bind(input.contact_id)
    .bind(member_id)
    .bind(input.channel.trim())
    .bind(&access_hash)
    .bind(ctx.now)
    .bind(expire_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let rv = quote.4 + 1;
    sqlx::query("UPDATE crm_quote SET sent_at = COALESCE(sent_at, $2), updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(quote_id)
        .bind(ctx.now)
        .bind(rv)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_quote.delivery",
        "crm_quote",
        Some(quote_id),
        None,
        Some(json!({"delivery_id": delivery_id, "contact_id": input.contact_id, "member_id": member_id, "channel": input.channel.trim(), "expire_at": expire_at})),
    )
    .await?;
    Ok(json!({"delivery_id": delivery_id, "row_version": rv}))
}

fn auth_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn hash_secret(value: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(value.as_bytes()))
}

/// API-02-020 客户查看收到的报价（仅被投递接收成员、有效期内、当前版本）。
pub async fn portal_quote_view(
    pool: &PgPool,
    principal: &hope_core::Principal,
    quote_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    if principal.realm != hope_core::Realm::Customer {
        return Err(ApiError::forbidden("仅客户成员可查看报价"));
    }
    let quote = sqlx::query_as::<_, (Uuid, String, i32, String, chrono::NaiveDate, bool, String, Option<Uuid>)>(
        "SELECT customer_id, code, revision, total::text, valid_until, current_flag, status, opportunity_id FROM crm_quote WHERE id = $1",
    )
    .bind(quote_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::conflict("02_020_QUOTE_ACCESS", "报价已撤销或过期"))?;
    if Some(quote.0) != principal.customer_id {
        return Err(ApiError::conflict(
            "02_020_QUOTE_ACCESS",
            "报价已撤销或过期",
        ));
    }
    let today = (now + Duration::hours(8)).date_naive();
    if !quote.5 || !matches!(quote.6.as_str(), "active" | "confirmed") || quote.4 < today {
        return Err(ApiError::conflict(
            "02_020_QUOTE_ACCESS",
            "报价已撤销或过期",
        ));
    }
    let delivery_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT id FROM crm_quote_delivery
        WHERE quote_id = $1 AND member_id = $2 AND revoked_at IS NULL
          AND (expire_at IS NULL OR expire_at > $3)
        ORDER BY sent_at DESC, id DESC LIMIT 1
        "#,
    )
    .bind(quote_id)
    .bind(principal.member_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some(delivery_id) = delivery_id else {
        return Err(ApiError::conflict(
            "02_020_QUOTE_ACCESS",
            "报价已撤销或过期",
        ));
    };
    let lines = sqlx::query_as::<_, (String, String, String, String, String, String)>(
        "SELECT title, quantity::text, unit, price::text, tax_rate::text, amount::text FROM crm_quote_line WHERE quote_id = $1 ORDER BY line_no",
    )
    .bind(quote_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let lines: Vec<Value> = lines
        .into_iter()
        .map(|(title, qty, unit, price, rate, amount)| {
            json!({
                "title": title,
                "qty": qty,
                "unit": unit,
                "unit_price": price,
                "tax_rate": rate,
                "amount": amount
            })
        })
        .collect();
    Ok(json!({
        "code": quote.1,
        "revision": quote.2,
        "lines": lines,
        "total": quote.3,
        "valid_until": quote.4.to_string(),
        // P0-2：服务端按当前成员匹配有效投递并下发；不返回访问令牌明文。
        "delivery_id": delivery_id
    }))
}

/// API-02-021 客户确认报价：仅接收人确认，服务端按投递记录核对；不视为成交。
pub async fn confirm_quote(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    quote_id: Uuid,
    input: &crate::models::QuoteConfirmReq,
) -> AppResult<Value> {
    let principal = ctx.principal;
    if principal.realm != hope_core::Realm::Customer {
        return Err(ApiError::forbidden("仅客户成员可确认报价"));
    }
    let quote = sqlx::query_as::<_, (Uuid, String, bool, i64, Option<DateTime<Utc>>)>(
        "SELECT customer_id, status, current_flag, row_version, confirmed_at FROM crm_quote WHERE id = $1 FOR UPDATE",
    )
    .bind(quote_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::conflict("02_021_STALE_QUOTE", "版本已被替代"))?;
    if Some(quote.0) != principal.customer_id {
        return Err(ApiError::conflict("02_021_STALE_QUOTE", "版本已被替代"));
    }
    // BE-B2-CONFIRM-AUTHZ-01：先校验接收人投递归属，再判断重复确认状态，
    // 防止非接收人（同客户其他成员或他客户成员）在报价已确认后拿到 200。
    let delivery: Option<(Uuid, Option<DateTime<Utc>>)> = match input.delivery_id {
        Some(did) => sqlx::query_as(
            "SELECT id, expire_at FROM crm_quote_delivery WHERE id = $1 AND quote_id = $2 AND member_id = $3 AND revoked_at IS NULL",
        )
        .bind(did)
        .bind(quote_id)
        .bind(principal.member_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?,
        None => sqlx::query_as(
            r#"
            SELECT id, expire_at FROM crm_quote_delivery
            WHERE quote_id = $1 AND member_id = $2 AND revoked_at IS NULL
            ORDER BY (confirmed_at IS NULL) ASC, sent_at DESC, id DESC LIMIT 1
            "#,
        )
        .bind(quote_id)
        .bind(principal.member_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?,
    };
    let Some((delivery_id, expire_at)) = delivery else {
        return Err(ApiError::conflict("02_021_STALE_QUOTE", "无有效投递接收人"));
    };
    if quote.1 == "confirmed" {
        return Ok(json!({
            "confirmed_at": quote.4.map(hope_core::format_beijing),
            "delivery_id": delivery_id,
            "row_version": quote.3
        }));
    }
    if quote.1 != "active" || !quote.2 {
        return Err(ApiError::conflict("02_021_STALE_QUOTE", "版本已被替代"));
    }
    if expire_at.is_some_and(|t| t <= ctx.now) {
        return Err(ApiError::conflict("02_021_STALE_QUOTE", "投递已过期"));
    }
    let rv = quote.3 + 1;
    sqlx::query(
        "UPDATE crm_quote SET status = 'confirmed', confirmed_at = $2, updated_at = $2, row_version = $3 WHERE id = $1",
    )
    .bind(quote_id)
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE crm_quote_delivery SET confirmed_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(delivery_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event = AuditEvent::allow(
        ctx.trace_key,
        principal.account_id.to_string(),
        "crm_quote.confirm",
        "crm_quote",
        Some(quote_id),
        Some(json!({"before": {"status": "active"}, "after": {"status": "confirmed", "delivery_id": delivery_id}})),
        ctx.now,
    )
    .with_account(Some(principal.account_id))
    .with_origin(ctx.origin)
    .with_scope(ctx.site_id, ctx.entity_id, Some(quote.0));
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "confirmed_at": hope_core::format_beijing(ctx.now),
        "delivery_id": delivery_id,
        "row_version": rv
    }))
}

// ---------------------------------------------------------------------------
// P0-4 最小复核对象：协作申请、归属申诉、客户删除申请、线索合并
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ReviewInput {
    pub kind: &'static str,
    pub customer_id: Option<Uuid>,
    pub lead_id: Option<Uuid>,
    pub target_customer_id: Option<Uuid>,
    pub target_lead_id: Option<Uuid>,
    pub evidence: Value,
    pub reason: String,
}

/// 创建复核申请（协作申请/归属申诉/客户删除申请），统一进入 crm_review 待复核队列。
pub async fn create_review(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &ReviewInput,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let applicant = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可发起申请"))?;
    let mut evidence = input.evidence.clone();
    if let Some(obj) = evidence.as_object_mut() {
        obj.insert("reason".into(), json!(input.reason.trim()));
        obj.insert("applicant_id".into(), json!(applicant));
    }
    if input.kind == "delete" {
        let cid = input
            .customer_id
            .ok_or_else(|| ApiError::invalid_field("customer_id", "缺少客户"))?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND merged_to IS NULL AND deleted_at IS NULL)",
        )
        .bind(cid)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::not_found());
        }
    }
    if (input.kind == "collaboration" || input.kind == "ownership")
        && input.customer_id.is_none()
        && input.lead_id.is_none()
    {
        return Err(ApiError::invalid_field("customer_id", "必须指定客户或线索"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO crm_review
            (kind, lead_id, customer_id, target_lead_id, target_customer_id, applicant_id,
             evidence, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8, $8)
        RETURNING id
        "#,
    )
    .bind(input.kind)
    .bind(input.lead_id)
    .bind(input.customer_id)
    .bind(input.target_lead_id)
    .bind(input.target_customer_id)
    .bind(applicant)
    .bind(&evidence)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_review.create",
        "crm_review",
        Some(id),
        None,
        Some(json!({"kind": input.kind, "customer_id": input.customer_id, "lead_id": input.lead_id, "reason": input.reason.trim()})),
    )
    .await?;
    Ok(json!({"review_id": id, "id": id, "state": "pending", "row_version": 1}))
}

/// API-02-060/061/062 归属及查重复核裁定/拒绝/撤回（SM0216-1-A01/A02/A03）。
pub async fn transition_review(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &crate::models::ReviewActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (String, String, Option<Uuid>, Option<Uuid>, Value, i64, Option<Uuid>)>(
        "SELECT kind, state, lead_id, customer_id, evidence, row_version, applicant_id FROM crm_review WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.5)?;
    let to = match (row.1.as_str(), act.as_str()) {
        ("pending", "sm0216-1-a01") => "approved",
        ("pending", "sm0216-1-a02") => "rejected",
        ("pending", "sm0216-1-a03") => "withdrawn",
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    // 归属校验（P1-3）：申请人只能撤回本人申请，且不得裁定本人申请；
    // 主管（all_authorized）非申请人可正常裁定。
    let applicant_emp = row.6;
    if to == "withdrawn" && applicant_emp.is_some() && applicant_emp != ctx.principal.employee_id {
        return Err(ApiError::forbidden("仅申请人可撤回申请"));
    }
    if matches!(to, "approved" | "rejected")
        && applicant_emp.is_some()
        && applicant_emp == ctx.principal.employee_id
    {
        return Err(ApiError::forbidden("申请人不得裁定本人申请"));
    }
    if to == "approved" {
        match row.0.as_str() {
            "delete" => {
                if let Some(cid) = row.3 {
                    sqlx::query("UPDATE crm_customer SET deleted_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND deleted_at IS NULL")
                        .bind(cid)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                }
            }
            "collaboration" => {
                let cid = row
                    .3
                    .ok_or_else(|| ApiError::invalid_field("customer_id", "缺少客户"))?;
                let emp = row
                    .4
                    .get("employee_id")
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .or_else(|| {
                        row.4
                            .get("proposed_employee_id")
                            .and_then(Value::as_str)
                            .and_then(|s| Uuid::parse_str(s).ok())
                    })
                    .ok_or_else(|| ApiError::invalid_field("evidence.employee_id", "缺少协作人"))?;
                let role = row
                    .4
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("viewer");
                let grants = row
                    .4
                    .get("grants")
                    .cloned()
                    .unwrap_or_else(|| json!(["view"]));
                sqlx::query(
                    "INSERT INTO crm_collaborator (customer_id, employee_id, role, grants, starts_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $5, $5)",
                )
                .bind(cid)
                .bind(emp)
                .bind(role)
                .bind(&grants)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
            "merge" => {
                // 客户合并申请批准后在同一事务执行关系迁移并写 merged_to（审批前不迁移）。
                let master = row
                    .3
                    .ok_or_else(|| ApiError::invalid_field("customer_id", "缺少主档"))?;
                let dup = row
                    .4
                    .get("duplicate_id")
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| {
                        ApiError::invalid_field("evidence.duplicate_id", "缺少重复档")
                    })?;
                crate::ops::execute_customer_merge(tx, ctx, master, dup).await?;
            }
            "ownership" => {
                if let Some(cid) = row.3 {
                    let emp = row
                        .4
                        .get("proposed_employee_id")
                        .and_then(Value::as_str)
                        .and_then(|s| Uuid::parse_str(s).ok());
                    if let Some(emp) = emp {
                        let info =
                            require_assignable_employee(tx, emp, ctx.now, ctx.principal.entity_id)
                                .await?;
                        let prior: Option<Uuid> = sqlx::query_scalar(
                            "SELECT owner_id FROM crm_customer WHERE id = $1 FOR UPDATE",
                        )
                        .bind(cid)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?
                        .flatten();
                        sqlx::query("UPDATE crm_customer SET owner_id = $2, dept_id = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1")
                            .bind(cid)
                            .bind(emp)
                            .bind(info.dept_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                        sqlx::query(
                            "INSERT INTO crm_assignment (customer_id, action, prior_owner, new_owner, actor_id, action_key, reason, effective_at, created_at, updated_at) VALUES ($1, 'transfer', $2, $3, $4, $5, $6, $7, $7, $7)",
                        )
                        .bind(cid)
                        .bind(prior)
                        .bind(emp)
                        .bind(ctx.principal.employee_id)
                        .bind(format!("ownership:{}:{}", ctx.trace_key, id))
                        .bind(input.reason.trim())
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                    }
                }
            }
            _ => {}
        }
    }
    let rv = row.5 + 1;
    sqlx::query(
        "UPDATE crm_review SET state = $2, decision = $3, handled_at = $4, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(input.reason.trim())
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_review.transition",
        "crm_review",
        Some(id),
        Some(json!({"state": row.1})),
        Some(json!({"state": to, "action_code": act, "reason": input.reason.trim()})),
    )
    .await?;
    let _ = row.2;
    Ok(json!({"id": id, "review_id": id, "state": to, "row_version": rv}))
}

/// 咨询交接结果人工核实（SM0209-1-A01 确认新建 / A02 确认追加 / A03 判无效，P0-4 A）。
pub async fn transition_inquiry(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &crate::models::InquiryActionReq,
) -> AppResult<Value> {
    require_text("reason", &input.reason, 1, 500)?;
    let act = action_code.to_ascii_lowercase();
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>, String, i64)>(
        "SELECT submission_id, lead_id, customer_id, result, row_version FROM crm_inquiry WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, row.4)?;
    let operator = ctx.principal.employee_id;
    let (to, lead_id, customer_id) = match act.as_str() {
        "sm0209-1-a01" => {
            if row.3 != "review" {
                return Err(ApiError::state_conflict(
                    "01_000_STATE",
                    "当前状态无适用状态转换",
                ));
            }
            let lid = if let Some(lid) = input.lead_id {
                let ok: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM crm_lead WHERE id = $1 AND merged_to IS NULL AND status NOT IN ('converted', 'invalid'))",
                )
                .bind(lid)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if !ok {
                    return Err(ApiError::invalid_field("lead_id", "目标线索不可用"));
                }
                lid
            } else {
                let sub = sqlx::query_as::<_, (Value, String)>(
                    "SELECT s.payload, COALESCE(f.kind, '官网') FROM cms_submission s LEFT JOIN cms_form f ON f.id = s.form_id WHERE s.id = $1",
                )
                .bind(row.0)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
                let phone = sub
                    .0
                    .get("phone")
                    .or_else(|| sub.0.get("mobile"))
                    .and_then(Value::as_str)
                    .map(str::trim);
                let email = sub.0.get("email").and_then(Value::as_str).map(str::trim);
                let company = sub.0.get("company").and_then(Value::as_str).map(str::trim);
                let person = sub.0.get("person").and_then(Value::as_str).map(str::trim);
                let code = new_code("L", ctx.now);
                let title = company
                    .filter(|s| !s.is_empty())
                    .or_else(|| person.filter(|s| !s.is_empty()))
                    .unwrap_or(&code);
                sqlx::query_scalar(
                    "INSERT INTO crm_lead (code, title, company, person, mobile, email, first_source, last_source, status, assignment, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $7, 'new', 'pending', $8, $8) RETURNING id",
                )
                .bind(&code)
                .bind(title)
                .bind(company)
                .bind(person)
                .bind(phone)
                .bind(email)
                .bind(&sub.1)
                .bind(ctx.now)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?
            };
            ("created", Some(lid), row.2)
        }
        "sm0209-1-a02" => {
            if row.3 != "review" {
                return Err(ApiError::state_conflict(
                    "01_000_STATE",
                    "当前状态无适用状态转换",
                ));
            }
            if input.lead_id.is_none() && input.customer_id.is_none() {
                return Err(ApiError::invalid_field(
                    "lead_id",
                    "确认追加必须指定线索或客户",
                ));
            }
            if let Some(lid) = input.lead_id {
                let ok: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM crm_lead WHERE id = $1 AND merged_to IS NULL AND status NOT IN ('converted', 'invalid'))",
                )
                .bind(lid)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if !ok {
                    return Err(ApiError::invalid_field("lead_id", "目标线索不可用"));
                }
            }
            if let Some(cid) = input.customer_id {
                let ok: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND merged_to IS NULL AND deleted_at IS NULL)",
                )
                .bind(cid)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if !ok {
                    return Err(ApiError::invalid_field("customer_id", "目标客户不可用"));
                }
            }
            (
                "appended",
                input.lead_id.or(row.1),
                input.customer_id.or(row.2),
            )
        }
        "sm0209-1-a03" => ("invalid", row.1, row.2),
        _ => {
            return Err(ApiError::state_conflict(
                "01_000_STATE",
                "当前状态无适用状态转换",
            ));
        }
    };
    let rv = row.4 + 1;
    sqlx::query(
        "UPDATE crm_inquiry SET result = $2, lead_id = $3, customer_id = $4, employee_id = COALESCE($5, employee_id), matched_at = $6, reason = $7, updated_at = $6, row_version = $8 WHERE id = $1",
    )
    .bind(id)
    .bind(to)
    .bind(lead_id)
    .bind(customer_id)
    .bind(operator)
    .bind(ctx.now)
    .bind(input.reason.trim())
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let submission_state = if to == "invalid" {
        "invalid"
    } else {
        "success"
    };
    sqlx::query(
        "UPDATE cms_submission SET process_state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 AND process_state = 'pending'",
    )
    .bind(row.0)
    .bind(submission_state)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_inquiry.transition",
        "crm_inquiry",
        Some(id),
        Some(json!({"result": row.3})),
        Some(json!({"result": to, "action_code": act, "reason": input.reason.trim(), "lead_id": lead_id, "customer_id": customer_id})),
    )
    .await?;
    Ok(json!({
        "id": id,
        "result": to,
        "lead_id": lead_id,
        "customer_id": customer_id,
        "row_version": rv
    }))
}

/// 线索合并：保留原咨询记录与来源，被合并线索标记 merged_to 并退出分配。
pub async fn merge_lead(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    source_id: Uuid,
    target_id: Uuid,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<Value> {
    require_text("reason", reason, 1, 500)?;
    if source_id == target_id {
        return Err(ApiError::invalid_field("target_lead_id", "不能与自身合并"));
    }
    let src = sqlx::query_as::<_, (String, Option<Uuid>, i64)>(
        "SELECT status, merged_to, row_version FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(source_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    hope_iam::check_if_match(true, if_match, src.2)?;
    if src.1.is_some() || src.0 == "converted" {
        return Err(ApiError::state_conflict(
            "02_MERGE_STATE",
            "当前状态不可合并",
        ));
    }
    let tgt = sqlx::query_as::<_, (String, Option<Uuid>)>(
        "SELECT status, merged_to FROM crm_lead WHERE id = $1 FOR UPDATE",
    )
    .bind(target_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("target_lead_id", "目标线索不存在"))?;
    if tgt.1.is_some() || tgt.0 == "invalid" {
        return Err(ApiError::invalid_field("target_lead_id", "目标线索不可用"));
    }
    let rv = src.2 + 1;
    sqlx::query(
        "UPDATE crm_lead SET merged_to = $2, status = 'invalid', invalid_reason = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(source_id)
    .bind(target_id)
    .bind(format!("合并至线索 {target_id}：{reason}"))
    .bind(ctx.now)
    .bind(rv)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("UPDATE desk_todo SET status = 'void', finished_at = $2, updated_at = $2, row_version = row_version + 1 WHERE object_type = 'crm_lead' AND object_id = $1 AND status = 'open'")
        .bind(source_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    sqlx::query(
        "INSERT INTO crm_assignment (lead_id, action, prior_owner, new_owner, actor_id, action_key, reason, effective_at, created_at, updated_at) VALUES ($1, 'merge', $2, $2, $3, $4, $5, $6, $6, $6)",
    )
    .bind(source_id)
    .bind(src.1)
    .bind(ctx.principal.employee_id)
    .bind(format!("merge:{}:{}", ctx.trace_key, source_id))
    .bind(reason)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "crm_lead.merge",
        "crm_lead",
        Some(source_id),
        Some(json!({"status": src.0, "merged_to": null})),
        Some(json!({"status": "invalid", "merged_to": target_id, "reason": reason})),
    )
    .await?;
    Ok(json!({"source_lead_id": source_id, "target_lead_id": target_id, "row_version": rv}))
}

/// 保留引用避免未使用告警（后续 B3/B4 客户全景回填）。
#[allow(dead_code)]
async fn _row_check(pool: &PgPool) -> AppResult<()> {
    let _ = sqlx::query("SELECT 1").execute(pool).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_classification_matches_ct_b01() {
        assert_eq!(classify_follow("phone", "未接通"), (true, false));
        assert_eq!(classify_follow("phone", "有意向"), (true, true));
        assert_eq!(classify_follow("note", "内部备注"), (false, false));
        assert_eq!(classify_follow("reminder", "系统提醒"), (false, false));
        assert_eq!(classify_follow("wechat", "客户回复有效"), (true, true));
        assert_eq!(classify_follow("visit", "已拜访"), (true, true));
        assert_eq!(classify_follow("email", "已发送未回复"), (false, false));
    }

    #[test]
    fn quote_decimal_rounding_is_exact() {
        let qty = parse_decimal("qty", "2", 14).unwrap();
        let price = parse_decimal("unit_price", "1000.50", 16).unwrap();
        let rate = parse_decimal("tax_rate", "0.13", 4).unwrap();
        let amount = round2(&(qty * price));
        assert_eq!(money(&amount), "2001.00");
        let tax = round2(&(amount.clone() * rate));
        assert_eq!(money(&tax), "260.13");
        let discount = parse_decimal("discount", "100.00", 18).unwrap();
        let total = round2(&(amount - discount + tax));
        assert_eq!(money(&total), "2161.13");
        // 禁止浮点：负数与非法文本被拒
        assert!(parse_decimal("discount", "-1", 18).is_err());
        assert!(parse_decimal("discount", "abc", 18).is_err());
    }
}
