use chrono::{DateTime, Utc};
use hope_core::{
    ApiError, AppResult, Decision, Effect, Principal, Realm, ScopeKind, TargetObject, evaluate,
    find_transition, format_beijing,
};
use hope_db::audit::{self, AuditEvent};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::auth::{load_rules, principal_for_account};
use crate::models::{
    AccessCheck, ContextSwitch, CreateSite, MeProfile, UpdateSite, UpdateSiteBranding,
};
use crate::state::SM0101_1;

pub struct WriteCtx<'a> {
    pub trace_key: &'a str,
    pub principal: &'a Principal,
    pub now: DateTime<Utc>,
    pub origin: &'a str,
}

impl<'a> WriteCtx<'a> {
    pub fn new(
        trace_key: &'a str,
        principal: &'a Principal,
        now: DateTime<Utc>,
        origin: &'a str,
    ) -> Self {
        Self {
            trace_key,
            principal,
            now,
            origin,
        }
    }
}

pub fn audit_event(
    ctx: &WriteCtx<'_>,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
) -> AuditEvent {
    AuditEvent::allow(
        ctx.trace_key,
        ctx.principal.account_id.to_string(),
        action,
        object_type,
        object_id,
        Some(json!({"before": before, "after": after})),
        ctx.now,
    )
    .with_account(Some(ctx.principal.account_id))
    .with_origin(ctx.origin)
}

pub async fn write_audit(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
) -> AppResult<Uuid> {
    audit::write_tx(
        tx,
        &audit_event(ctx, action, object_type, object_id, before, after),
    )
    .await
    .map_err(ApiError::internal)
}

pub async fn write_policy_event(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    subject_kind: &str,
    subject_id: Uuid,
    prior: Option<Value>,
    current: Value,
    reason: &str,
) -> AppResult<Uuid> {
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_policy_event
            (actor_id, subject_kind, subject_id, prior, current_spec, reason, effective_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7, $7)
        RETURNING id
        "#,
    )
    .bind(ctx.principal.account_id)
    .bind(subject_kind)
    .bind(subject_id)
    .bind(prior)
    .bind(current)
    .bind(reason)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(id)
}

pub fn require_len(field: &str, value: &str, min: usize, max: usize) -> AppResult<()> {
    let len = value.trim().chars().count();
    if len < min || len > max {
        return Err(ApiError::invalid_field(
            field,
            format!("长度需在 {min}..={max} 字符之间"),
        ));
    }
    Ok(())
}

pub fn check_if_match(required: bool, header: Option<&str>, current: i64) -> AppResult<()> {
    if !required {
        return Ok(());
    }
    let Some(raw) = header else {
        return Err(ApiError::version_required());
    };
    let cleaned = raw.trim().trim_matches('"');
    let parsed: i64 = cleaned
        .parse()
        .map_err(|_| ApiError::invalid_field("If-Match", "版本格式非法"))?;
    if parsed != current {
        return Err(ApiError::stale_version());
    }
    Ok(())
}

pub async fn dept_ancestors(pool: &PgPool, dept_id: Uuid) -> AppResult<Vec<Uuid>> {
    sqlx::query_scalar(
        r#"
        WITH RECURSIVE anc AS (
            SELECT id, parent_id FROM org_dept WHERE id = $1
            UNION ALL
            SELECT d.id, d.parent_id FROM org_dept d JOIN anc a ON d.id = a.parent_id
        )
        SELECT id FROM anc
        "#,
    )
    .bind(dept_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)
}

pub struct EmployeeContext {
    pub dept_id: Option<Uuid>,
    pub ancestors: Vec<Uuid>,
    pub entity_id: Option<Uuid>,
}

pub async fn employee_context(
    pool: &PgPool,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<EmployeeContext> {
    let dept_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT dept_id FROM org_assignment
        WHERE employee_id = $1 AND primary_job
          AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(employee_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let mut ancestors = Vec::new();
    let mut entity_id = None;
    if let Some(dept) = dept_id {
        ancestors = dept_ancestors(pool, dept).await?;
        entity_id =
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT entity_id FROM org_dept WHERE id = $1")
                .bind(dept)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .flatten();
    }
    Ok(EmployeeContext {
        dept_id,
        ancestors,
        entity_id,
    })
}

async fn employee_of_account(pool: &PgPool, account_id: Uuid) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar::<_, Option<Uuid>>("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(account_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)
        .map(|v| v.flatten())
}

/// 按资源与对象编号构造逐对象鉴权目标；目标不存在返回 404。
pub async fn load_target(
    pool: &PgPool,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<TargetObject> {
    let static_resource = match resource {
        "org_dept" => "org_dept",
        "org_position" => "org_position",
        "org_employee" => "org_employee",
        "org_assignment" => "org_assignment",
        "org_head" => "org_head",
        "org_handover" => "org_handover",
        "org_handover_item" => "org_handover_item",
        "iam_account" => "iam_account",
        "iam_role" => "iam_role",
        "iam_binding" => "iam_binding",
        "iam_rule" => "iam_rule",
        "iam_member" => "iam_member",
        "sys_entity" => "sys_entity",
        "cms_site" => "cms_site",
        "sys_setting" => "sys_setting",
        "sys_dict_item" => "sys_dict_item",
        "sys_calendar" => "sys_calendar",
        "sys_calendar_day" => "sys_calendar_day",
        "sys_profile" => "sys_profile",
        "sys_audit" => "sys_audit",
        _ => "unknown",
    };
    let mut t = TargetObject {
        resource: static_resource,
        id,
        ..Default::default()
    };
    match resource {
        "org_dept" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>)>(
                "SELECT entity_id, parent_id FROM org_dept WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.entity_id = row.0;
            t.dept_id = Some(id);
            t.dept_ancestors = dept_ancestors(pool, id).await?;
        }
        "org_position" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_position WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
        }
        "org_employee" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            let ctx = employee_context(pool, id, now).await?;
            t.owner_employee_id = Some(id);
            t.dept_id = ctx.dept_id;
            t.dept_ancestors = ctx.ancestors;
            t.entity_id = ctx.entity_id;
        }
        "org_assignment" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT employee_id, dept_id FROM org_assignment WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            let ctx = employee_context(pool, row.0, now).await?;
            t.owner_employee_id = Some(row.0);
            t.dept_id = Some(row.1);
            t.dept_ancestors = dept_ancestors(pool, row.1).await?;
            t.entity_id = ctx.entity_id;
        }
        "org_head" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT dept_id, employee_id FROM org_head WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            let ctx = employee_context(pool, row.1, now).await?;
            t.dept_id = Some(row.0);
            t.dept_ancestors = dept_ancestors(pool, row.0).await?;
            t.owner_employee_id = Some(row.1);
            t.entity_id = ctx.entity_id;
        }
        "org_handover" => {
            let emp: Uuid =
                sqlx::query_scalar("SELECT employee_id FROM org_handover WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            let ctx = employee_context(pool, emp, now).await?;
            t.owner_employee_id = Some(emp);
            t.dept_id = ctx.dept_id;
            t.dept_ancestors = ctx.ancestors;
            t.entity_id = ctx.entity_id;
        }
        "org_handover_item" => {
            let emp: Uuid = sqlx::query_scalar(
                "SELECT h.employee_id FROM org_handover_item i JOIN org_handover h ON h.id = i.handover_id WHERE i.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            let ctx = employee_context(pool, emp, now).await?;
            t.owner_employee_id = Some(emp);
            t.dept_id = ctx.dept_id;
            t.dept_ancestors = ctx.ancestors;
            t.entity_id = ctx.entity_id;
        }
        "iam_account" => {
            let emp = employee_of_account(pool, id)
                .await?
                .ok_or_else(ApiError::not_found)?;
            let ctx = employee_context(pool, emp, now).await?;
            t.owner_account_id = Some(id);
            t.owner_employee_id = Some(emp);
            t.dept_id = ctx.dept_id;
            t.dept_ancestors = ctx.ancestors;
            t.entity_id = ctx.entity_id;
        }
        "iam_role" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_role WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
        }
        "iam_binding" => {
            let account_id: Uuid =
                sqlx::query_scalar("SELECT account_id FROM iam_binding WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = Some(account_id);
            if let Some(emp) = employee_of_account(pool, account_id).await? {
                let ctx = employee_context(pool, emp, now).await?;
                t.owner_employee_id = Some(emp);
                t.dept_id = ctx.dept_id;
                t.dept_ancestors = ctx.ancestors;
                t.entity_id = ctx.entity_id;
            }
        }
        "iam_rule" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_rule WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
        }
        "iam_member" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT account_id, customer_id FROM iam_member WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = Some(row.0);
            t.customer_id = Some(row.1);
        }
        "sys_entity" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_entity WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            t.entity_id = Some(id);
        }
        "cms_site" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cms_site WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            t.site_id = Some(id);
        }
        "sys_setting" => {
            let row = sqlx::query_as::<_, (String, String)>(
                "SELECT scope_type, scope_key FROM sys_setting WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            match row.0.as_str() {
                "entity" => t.entity_id = row.1.parse().ok(),
                "site" => t.site_id = row.1.parse().ok(),
                "dept" => {
                    if let Ok(dept) = row.1.parse::<Uuid>() {
                        t.dept_id = Some(dept);
                        t.dept_ancestors = dept_ancestors(pool, dept).await?;
                    }
                }
                _ => {}
            }
        }
        "sys_dict_item" | "sys_calendar" | "sys_calendar_day" => {
            let table = match resource {
                "sys_dict_item" => "sys_dict_item",
                "sys_calendar" => "sys_calendar",
                _ => "sys_calendar_day",
            };
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = $1)");
            let exists: bool = sqlx::query_scalar(&sql)
                .bind(id)
                .fetch_one(pool)
                .await
                .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
        }
        "sys_profile" => {
            let entity_id: Uuid =
                sqlx::query_scalar("SELECT default_entity_id FROM sys_profile WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.entity_id = Some(entity_id);
        }
        "sys_audit" => {
            let account_id: Option<Uuid> =
                sqlx::query_scalar("SELECT account_id FROM sys_audit WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .flatten();
            t.owner_account_id = account_id;
        }
        _ => return Err(ApiError::not_found()),
    }
    Ok(t)
}

pub async fn authorize(
    pool: &PgPool,
    principal: &Principal,
    target: &TargetObject,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<Decision> {
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    Ok(evaluate(principal, &rules, target, resource, action, now))
}

/// 逐对象鉴权；拒绝时写审计（独立事务，不随业务回滚）并返回 403。
pub async fn authorize_or_deny(
    pool: &PgPool,
    trace_key: &str,
    principal: &Principal,
    target: &TargetObject,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<Decision> {
    let decision = authorize(pool, principal, target, resource, action, now).await?;
    if !decision.allowed {
        audit::record_denied(
            pool,
            AuditEvent::allow(
                trace_key,
                principal.account_id.to_string(),
                format!("authz.{resource}.{action}"),
                resource,
                Some(target.id),
                Some(json!({
                    "allowed": false,
                    "reason": decision.reason,
                    "site_id": target.site_id,
                    "entity_id": target.entity_id,
                    "customer_id": target.customer_id,
                })),
                now,
            )
            .with_account(Some(principal.account_id))
            .with_reason(decision.reason)
            .with_origin("api"),
        )
        .await;
        return Err(ApiError::forbidden("无权限访问该对象"));
    }
    Ok(decision)
}

fn table_for_resource(resource: &str) -> Option<&'static str> {
    Some(match resource {
        "org_dept" => "org_dept",
        "org_position" => "org_position",
        "org_employee" => "org_employee",
        "org_assignment" => "org_assignment",
        "org_head" => "org_head",
        "org_handover" => "org_handover",
        "org_handover_item" => "org_handover_item",
        "iam_account" => "iam_account",
        "iam_role" => "iam_role",
        "iam_binding" => "iam_binding",
        "iam_rule" => "iam_rule",
        "iam_member" => "iam_member",
        "iam_session" => "iam_session",
        "sys_entity" => "sys_entity",
        "cms_site" => "cms_site",
        "sys_setting" => "sys_setting",
        "sys_dict_item" => "sys_dict_item",
        "sys_calendar" => "sys_calendar",
        "sys_calendar_day" => "sys_calendar_day",
        "sys_profile" => "sys_profile",
        "sys_audit" => "sys_audit",
        _ => return None,
    })
}

pub async fn list_records(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<Vec<Value>> {
    let table = table_for_resource(resource).ok_or_else(ApiError::not_found)?;
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let has_any = rules.iter().any(|r| {
        r.effect == Effect::Allow
            && (r.resource == "*" || r.resource == resource)
            && (r.action == "*" || r.action == action)
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    });
    if !has_any {
        return Err(ApiError::forbidden("无列表访问权限"));
    }
    let sql = format!(
        "SELECT to_jsonb(t) AS row FROM {table} t ORDER BY t.updated_at DESC, t.id DESC LIMIT 500"
    );
    let rows = sqlx::query(&sql)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?;
    let mut out = Vec::new();
    for row in rows {
        let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| ApiError::internal("row id missing"))?;
        let target = load_target(pool, resource, id, now).await?;
        let decision = evaluate(principal, &rules, &target, resource, action, now);
        if decision.allowed {
            hope_db::replay::scrub_public(&mut value);
            out.push(value);
        }
    }
    Ok(out)
}

pub async fn get_record(
    pool: &PgPool,
    trace_key: &str,
    principal: &Principal,
    resource: &str,
    action: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let table = table_for_resource(resource).ok_or_else(ApiError::not_found)?;
    let target = load_target(pool, resource, id, now).await?;
    authorize_or_deny(pool, trace_key, principal, &target, resource, action, now).await?;
    let sql = format!("SELECT to_jsonb(t) AS row FROM {table} t WHERE t.id = $1");
    let row = sqlx::query(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?;
    let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
    hope_db::replay::scrub_public(&mut value);
    Ok(value)
}

pub async fn access_check(
    pool: &PgPool,
    actor: &Principal,
    trace_key: &str,
    input: &AccessCheck,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let actor_target = TargetObject {
        resource: "access_check",
        id: input.account_id,
        ..Default::default()
    };
    authorize_or_deny(
        pool,
        trace_key,
        actor,
        &actor_target,
        "access_check",
        "execute",
        now,
    )
    .await?;
    let principal = principal_for_account(pool, input.account_id, None, now).await?;
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let target = load_target(pool, &input.resource, input.object_id, now).await?;
    let decision = evaluate(
        &principal,
        &rules,
        &target,
        &input.resource,
        &input.action,
        now,
    );
    Ok(json!({
        "allowed": decision.allowed,
        "matched": decision.matched,
        "deny_matched": decision.deny_matched,
        "fields": decision.fields,
        "reason": decision.reason,
        "account_id": input.account_id,
        "resource": input.resource,
        "object_id": input.object_id,
        "action": input.action,
    }))
}

// ---------------------------------------------------------------------------
// 站点登记与配置（B1 承接模块 01.01 站点档案，装修与发布在 B2）
// ---------------------------------------------------------------------------

pub async fn create_site(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateSite,
) -> AppResult<Uuid> {
    require_len("code", &input.code, 1, 40)?;
    require_len("name", &input.name, 1, 120)?;
    require_len("company", &input.company, 1, 200)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cms_site WHERE code = $1)")
        .bind(input.code.trim())
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("01_010_SITE_CODE", "站点编码冲突"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_site
            (code, name, company, contacts, branding, seo, portal_policy, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'draft', $8, $8)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(input.name.trim())
    .bind(input.company.trim())
    .bind(&input.contacts)
    .bind(&input.branding)
    .bind(&input.seo)
    .bind(&input.portal_policy)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "cms_site.create",
        "cms_site",
        Some(id),
        None,
        Some(json!({
            "code": input.code.trim(),
            "name": input.name.trim(),
            "company": input.company.trim(),
            "status": "draft"
        })),
    )
    .await?;
    Ok(id)
}

pub async fn update_site(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdateSite,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (String, String, i64, String)>(
        "SELECT name, company, row_version, status FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    if row.3 == "recycled" {
        return Err(ApiError::state_conflict(
            "01_034_STATE",
            "回收站站点不可编辑",
        ));
    }
    if let Some(name) = &input.name {
        require_len("name", name, 1, 120)?;
    }
    if let Some(company) = &input.company {
        require_len("company", company, 1, 200)?;
    }
    let new_version = row.2 + 1;
    let new_name = input.name.clone().unwrap_or(row.0.clone());
    let new_company = input.company.clone().unwrap_or(row.1.clone());
    sqlx::query(
        r#"
        UPDATE cms_site
        SET name = $2, company = $3,
            contacts = COALESCE($4, contacts),
            seo = COALESCE($5, seo),
            updated_at = $6, row_version = $7
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(&new_name)
    .bind(&new_company)
    .bind(&input.contacts)
    .bind(&input.seo)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "cms_site.update",
        "cms_site",
        Some(id),
        Some(json!({"name": row.0, "company": row.1})),
        Some(json!({"name": new_name, "company": new_company})),
    )
    .await?;
    Ok((id, new_version))
}

pub async fn update_site_branding(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdateSiteBranding,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (Value, Value, i64)>(
        "SELECT branding, portal_policy, row_version FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    let new_version = row.2 + 1;
    sqlx::query(
        "UPDATE cms_site SET branding = $2, portal_policy = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(&input.branding)
    .bind(&input.portal_policy)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "cms_site.branding",
        "cms_site",
        Some(id),
        Some(json!({"branding": row.0, "portal_policy": row.1})),
        Some(json!({"branding": input.branding, "portal_policy": input.portal_policy})),
    )
    .await?;
    Ok((id, new_version))
}

/// 站点状态机动作族：enable(A01/A02/A03)、maintenance(A04)、disable(A05/A06)、recycle(A07/A08)、restore(A09)。
pub async fn transition_site(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    family: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<(Uuid, String, i64, String, Uuid)> {
    require_len("reason", reason, 1, 500)?;
    let row = sqlx::query_as::<_, (String, i64, String, String, Value)>(
        "SELECT status, row_version, name, company, contacts FROM cms_site WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let candidates: Vec<&str> = match family {
        "enable" => vec!["SM0101-1-A01", "SM0101-1-A02", "SM0101-1-A03"],
        "maintenance" => vec!["SM0101-1-A04"],
        "disable" => vec!["SM0101-1-A05", "SM0101-1-A06"],
        "recycle" => vec!["SM0101-1-A07", "SM0101-1-A08"],
        "restore" => vec!["SM0101-1-A09"],
        _ => return Err(ApiError::state_conflict("01_000_STATE", "未定义状态动作")),
    };
    let transition = candidates
        .iter()
        .find_map(|code| find_transition(&SM0101_1, &row.0, code))
        .ok_or_else(|| ApiError::state_conflict("01_000_STATE", "当前状态无适用状态转换"))?;
    if family == "enable" && (row.2.trim().is_empty() || row.3.trim().is_empty()) {
        return Err(ApiError::guard("01_036_GUARD", "站点基础资料不完整"));
    }
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE cms_site SET status = $2, deleted_at = CASE WHEN $2 = 'recycled' THEN $3 ELSE deleted_at END, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(transition.to)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit(
        tx,
        ctx,
        "cms_site.transition",
        "cms_site",
        Some(id),
        Some(json!({"status": row.0})),
        Some(json!({"status": transition.to, "action_code": transition.code})),
    )
    .await?;
    Ok((
        id,
        transition.to.to_string(),
        new_version,
        transition.code.to_string(),
        audit_id,
    ))
}

// ---------------------------------------------------------------------------
// 客户空间与本人资料
// ---------------------------------------------------------------------------

pub async fn contexts(
    pool: &PgPool,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<Vec<Value>> {
    match principal.realm {
        Realm::Customer => {
            let member_id = principal
                .member_id
                .ok_or_else(|| ApiError::forbidden("缺少客户成员身份"))?;
            let rows = sqlx::query_as::<_, (Uuid, Uuid, String, Uuid, String)>(
                r#"
                SELECT m.id, m.customer_id, s.company, s.id, s.code
                FROM iam_member m
                JOIN iam_member_site ms ON ms.member_id = m.id
                JOIN cms_site s ON s.id = ms.site_id
                WHERE m.id = $1 AND m.state = 'active'
                  AND (m.ends_at IS NULL OR m.ends_at > $2)
                  AND ms.starts_at <= $2 AND (ms.ends_at IS NULL OR ms.ends_at > $2)
                  AND s.status NOT IN ('disabled', 'recycled')
                ORDER BY s.name ASC
                "#,
            )
            .bind(member_id)
            .bind(now)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?;
            Ok(rows
                .into_iter()
                .map(|(mid, cid, company, sid, host)| {
                    json!({
                        "member_id": mid,
                        "customer_id": cid,
                        "company": company,
                        "site_id": sid,
                        "host": host,
                        "current": principal.site_id == Some(sid)
                    })
                })
                .collect())
        }
        Realm::Staff => {
            let rows = sqlx::query_as::<_, (Uuid, String, String, String)>(
                "SELECT id, code, name, company FROM cms_site WHERE status NOT IN ('recycled') ORDER BY name ASC",
            )
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?;
            Ok(rows
                .into_iter()
                .map(|(sid, code, _name, company)| {
                    json!({
                        "member_id": Value::Null,
                        "customer_id": Value::Null,
                        "company": company,
                        "site_id": sid,
                        "host": code,
                        "current": principal.site_id == Some(sid)
                    })
                })
                .collect())
        }
    }
}

pub async fn switch_context(
    pool: &PgPool,
    trace_key: &str,
    principal: &Principal,
    input: &ContextSwitch,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::forbidden("仅客户账号可切换企业空间"));
    }
    let member: Option<(Uuid, Uuid)> = sqlx::query_as(
        r#"
        SELECT id, customer_id FROM iam_member
        WHERE account_id = $1 AND customer_id = $2 AND state = 'active'
          AND (ends_at IS NULL OR ends_at > $3)
        "#,
    )
    .bind(principal.account_id)
    .bind(input.customer_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let Some((member_id, customer_id)) = member else {
        audit::record_denied(
            pool,
            AuditEvent::allow(
                trace_key,
                principal.account_id.to_string(),
                "portal.context_switch",
                "iam_member",
                None,
                Some(json!({"customer_id": input.customer_id, "site_id": input.site_id})),
                now,
            )
            .with_account(Some(principal.account_id))
            .with_reason("cross_customer_or_member_invalid")
            .with_origin("api"),
        )
        .await;
        return Err(ApiError::forbidden("无权限进入该企业空间"));
    };
    let site_ok: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_member_site ms JOIN cms_site s ON s.id = ms.site_id
            WHERE ms.member_id = $1 AND ms.site_id = $2
              AND ms.starts_at <= $3 AND (ms.ends_at IS NULL OR ms.ends_at > $3)
              AND s.status NOT IN ('disabled', 'recycled')
        )
        "#,
    )
    .bind(member_id)
    .bind(input.site_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    if !site_ok {
        audit::record_denied(
            pool,
            AuditEvent::allow(
                trace_key,
                principal.account_id.to_string(),
                "portal.context_switch",
                "cms_site",
                Some(input.site_id),
                Some(json!({"customer_id": input.customer_id, "site_id": input.site_id})),
                now,
            )
            .with_account(Some(principal.account_id))
            .with_reason("cross_site_or_not_member")
            .with_origin("api"),
        )
        .await;
        return Err(ApiError::forbidden("无权限进入该站点"));
    }
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_session SET site_id = $2, member_id = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(principal.session_id)
    .bind(input.site_id)
    .bind(member_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    let ctx = WriteCtx::new(trace_key, principal, now, "api");
    write_audit(
        &mut tx,
        &ctx,
        "portal.context_switch",
        "iam_member",
        Some(member_id),
        Some(json!({"site_id": principal.site_id})),
        Some(json!({"site_id": input.site_id, "customer_id": customer_id})),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(json!({
        "member_id": member_id,
        "customer_id": customer_id,
        "site_id": input.site_id,
        "current": true
    }))
}

pub async fn update_me_profile(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    if_match: Option<&str>,
    input: &MeProfile,
) -> AppResult<Value> {
    if ctx.principal.realm != Realm::Staff {
        return Err(ApiError::forbidden("客户账号暂不支持修改展示资料"));
    }
    let emp_id = ctx.principal.employee_id.ok_or_else(ApiError::not_found)?;
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT name, row_version FROM org_employee WHERE id = $1 FOR UPDATE",
    )
    .bind(emp_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let new_name = match &input.display_name {
        Some(name) => {
            let trimmed = name.trim();
            require_len("display_name", trimmed, 1, 80)?;
            trimmed.to_string()
        }
        None => row.0.clone(),
    };
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE org_employee SET name = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(emp_id)
    .bind(&new_name)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "portal.me_profile",
        "org_employee",
        Some(emp_id),
        Some(json!({"display_name": row.0})),
        Some(json!({"display_name": new_name, "avatar_id": input.avatar_id})),
    )
    .await?;
    Ok(json!({
        "display_name": new_name,
        "avatar_id": input.avatar_id,
        "row_version": new_version,
        "updated_at": format_beijing(ctx.now),
    }))
}

/// 查询当前身份及权限（auth/me）。
pub async fn me_view(pool: &PgPool, principal: &Principal, now: DateTime<Utc>) -> AppResult<Value> {
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let mut permissions = Vec::new();
    for point in hope_core::catalog() {
        let allowed = rules.iter().any(|r| {
            r.effect == Effect::Allow
                && (r.resource == "*" || r.resource == point.resource)
                && (r.action == "*" || r.action == point.action)
                && r.starts_at <= now
                && r.ends_at.is_none_or(|e| e > now)
        }) && !rules.iter().any(|r| {
            r.effect == Effect::Deny
                && r.scope_kind == ScopeKind::AllAuthorized
                && (r.resource == "*" || r.resource == point.resource)
                && (r.action == "*" || r.action == point.action)
        });
        if allowed {
            permissions.push(json!({
                "api_id": point.api_id,
                "code": point.code,
                "resource": point.resource,
                "action": point.action,
            }));
        }
    }
    Ok(json!({
        "account_id": principal.account_id,
        "realm": principal.realm,
        "display_name": principal.display_name,
        "employee_id": principal.employee_id,
        "customer_id": principal.customer_id,
        "member_id": principal.member_id,
        "session_id": principal.session_id,
        "site_id": principal.site_id,
        "primary_dept_id": principal.primary_dept_id,
        "permissions": permissions,
    }))
}
