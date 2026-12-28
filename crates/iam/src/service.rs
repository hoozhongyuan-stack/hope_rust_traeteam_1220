use chrono::{DateTime, Duration, Utc};
use hope_core::{
    ApiError, AppResult, Decision, Effect, FieldModes, Principal, Realm, ScopeKind, TargetObject,
    apply_contact_method_modes, apply_field_modes, evaluate, find_transition,
};
use hope_db::audit::{self, AuditEvent};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::auth::{load_rules, load_rules_in, principal_for_account, principal_for_account_in};
use crate::models::{
    AccessCheck, ContextSwitch, CreateSite, MeProfile, SiteCodeReq, UpdateSite, UpdateSiteBranding,
};
use crate::state::SM0101_1;

#[derive(Clone)]
pub struct WriteCtx<'a> {
    pub trace_key: &'a str,
    pub principal: &'a Principal,
    pub now: DateTime<Utc>,
    pub origin: &'a str,
    pub site_id: Option<Uuid>,
    pub entity_id: Option<Uuid>,
    pub customer_id: Option<Uuid>,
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
            site_id: principal.site_id,
            entity_id: principal.entity_id,
            customer_id: principal.customer_id,
        }
    }

    pub fn scoped_site(&self, site_id: Uuid) -> Self {
        let mut c = self.clone();
        c.site_id = Some(site_id);
        c
    }

    pub fn scoped_entity(&self, entity_id: Uuid) -> Self {
        let mut c = self.clone();
        c.entity_id = Some(entity_id);
        c
    }

    pub fn scoped_customer(&self, customer_id: Uuid) -> Self {
        let mut c = self.clone();
        c.customer_id = Some(customer_id);
        c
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
    .with_scope(ctx.site_id, ctx.entity_id, ctx.customer_id)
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

/// 审计差异脱敏：递归掩码联系方式、证件号、开票信息等敏感字段（B1-R07），
/// 保证站点 contacts、主体 legal_no/billing 等不以明文进入 sys_audit。
fn redacted_for_audit(value: &Value) -> Value {
    let mut cloned = value.clone();
    hope_core::redact::redact_json(&mut cloned);
    cloned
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
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    dept_ancestors_in(&mut conn, dept_id).await
}

pub async fn dept_ancestors_in(
    conn: &mut sqlx::PgConnection,
    dept_id: Uuid,
) -> AppResult<Vec<Uuid>> {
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
    .fetch_all(&mut *conn)
    .await
    .map_err(ApiError::internal)
}

/// 把客户协作人加入目标对象，供 self_and_collab 范围判定。
pub async fn attach_customer_collab(
    pool: &PgPool,
    t: &mut TargetObject,
    customer_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let Some(cid) = customer_id else {
        return Ok(());
    };
    let collaborators: Vec<Uuid> = sqlx::query_scalar(
        "SELECT employee_id FROM crm_collaborator WHERE customer_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2) AND revoked_at IS NULL",
    )
    .bind(cid)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    for emp in collaborators {
        if !t.collaborator_employee_ids.contains(&emp) {
            t.collaborator_employee_ids.push(emp);
        }
    }
    Ok(())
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
    let mut conn = pool.acquire().await.map_err(ApiError::internal)?;
    employee_of_account_in(&mut conn, account_id).await
}

async fn employee_of_account_in(
    conn: &mut sqlx::PgConnection,
    account_id: Uuid,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar::<_, Option<Uuid>>("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(account_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(ApiError::internal)
        .map(|v| v.flatten())
}

/// B3 合同对象范围属性：主体、归属员工/部门（含祖先链）、客户与有效协作人。
async fn fill_ct_contract_target(
    pool: &PgPool,
    t: &mut TargetObject,
    contract_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let row = sqlx::query_as::<_, (Uuid, Uuid, Uuid, Uuid)>(
        "SELECT entity_id, owner_id, dept_id, customer_id FROM ct_contract WHERE id = $1",
    )
    .bind(contract_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    t.entity_id = Some(row.0);
    t.owner_employee_id = Some(row.1);
    t.dept_id = Some(row.2);
    t.dept_ancestors = dept_ancestors(pool, row.2).await?;
    t.customer_id = Some(row.3);
    t.collaborator_employee_ids = sqlx::query_scalar(
        "SELECT employee_id FROM ct_member WHERE contract_id = $1 AND valid_from <= $2 AND (valid_to IS NULL OR valid_to > $2)",
    )
    .bind(contract_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// B3 S2 项目交付对象范围属性：主体/客户取主合同与项目，归属项目经理，部门取经理主岗，
/// 协作人含合同经办、合同协作人与项目成员（员工）。
async fn fill_pm_project_target(
    pool: &PgPool,
    t: &mut TargetObject,
    project_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let row = sqlx::query_as::<_, (Uuid, Uuid, Uuid, Option<Uuid>, Uuid)>(
        "SELECT p.contract_id, p.customer_id, p.manager_id, c.entity_id, c.owner_id FROM pm_project p JOIN ct_contract c ON c.id = p.contract_id WHERE p.id = $1",
    )
    .bind(project_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    t.entity_id = row.3;
    t.customer_id = Some(row.1);
    t.owner_employee_id = Some(row.2);
    let ctx = employee_context(pool, row.2, now).await?;
    t.dept_id = ctx.dept_id;
    t.dept_ancestors = ctx.ancestors;
    if !t.collaborator_employee_ids.contains(&row.4) {
        t.collaborator_employee_ids.push(row.4);
    }
    let contract_members: Vec<Uuid> = sqlx::query_scalar(
        "SELECT employee_id FROM ct_member WHERE contract_id = $1 AND valid_from <= $2 AND (valid_to IS NULL OR valid_to > $2)",
    )
    .bind(row.0)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let project_members: Vec<Uuid> = sqlx::query_scalar(
        "SELECT employee_id FROM pm_member WHERE project_id = $1 AND employee_id IS NOT NULL AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)",
    )
    .bind(project_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    for e in contract_members.into_iter().chain(project_members) {
        if !t.collaborator_employee_ids.contains(&e) {
            t.collaborator_employee_ids.push(e);
        }
    }
    // 交付主管对象范围：项目经理的上级管理链与项目经理部门（含祖先部门）在任负责人。
    let supervisor_chain: Vec<Uuid> = sqlx::query_scalar(
        r#"
        WITH RECURSIVE up(emp, mgr, depth) AS (
            SELECT $1::uuid, a.manager_id, 1
            FROM org_assignment a
            WHERE a.employee_id = $1 AND a.primary_job
              AND a.starts_at <= $2 AND (a.ends_at IS NULL OR a.ends_at > $2)
            UNION ALL
            SELECT u.mgr, a.manager_id, u.depth + 1
            FROM up u
            JOIN org_assignment a ON a.employee_id = u.mgr AND a.primary_job
              AND a.starts_at <= $2 AND (a.ends_at IS NULL OR a.ends_at > $2)
            WHERE u.mgr IS NOT NULL AND u.depth < 10
        )
        SELECT DISTINCT mgr FROM up WHERE mgr IS NOT NULL
        "#,
    )
    .bind(row.2)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let dept_heads: Vec<Uuid> = sqlx::query_scalar(
        r#"
        WITH RECURSIVE dept_tree(id) AS (
            SELECT a.dept_id
            FROM org_assignment a
            WHERE a.employee_id = $1 AND a.primary_job
              AND a.starts_at <= $2 AND (a.ends_at IS NULL OR a.ends_at > $2)
            UNION ALL
            SELECT d.parent_id FROM org_dept d JOIN dept_tree t ON d.id = t.id
            WHERE d.parent_id IS NOT NULL
        )
        SELECT DISTINCT h.employee_id
        FROM org_head h JOIN dept_tree t ON t.id = h.dept_id
        WHERE h.starts_at <= $2 AND (h.ends_at IS NULL OR h.ends_at > $2)
        "#,
    )
    .bind(row.2)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    for e in supervisor_chain.into_iter().chain(dept_heads) {
        if !t.collaborator_employee_ids.contains(&e) {
            t.collaborator_employee_ids.push(e);
        }
    }
    Ok(())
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
        "session" | "iam_session" => "session",
        "sys_entity" => "sys_entity",
        "cms_site" => "cms_site",
        "sys_setting" => "sys_setting",
        "sys_dict_item" => "sys_dict_item",
        "sys_calendar" => "sys_calendar",
        "sys_calendar_day" => "sys_calendar_day",
        "org_position_role" => "org_position_role",
        "sys_profile" => "sys_profile",
        "sys_audit" => "sys_audit",
        "cms_page" => "cms_page",
        "cms_page_version" => "cms_page_version",
        "cms_content" => "cms_content",
        "cms_content_version" => "cms_content_version",
        "cms_release" => "cms_release",
        "cms_release_item" => "cms_release_item",
        "cms_form" => "cms_form",
        "cms_submission" => "cms_submission",
        "cms_campaign" => "cms_campaign",
        "cms_prompt" => "cms_prompt",
        "cms_visit_event" => "cms_visit_event",
        "cms_seo_rule" => "cms_seo_rule",
        "cms_seo_issue" => "cms_seo_issue",
        "cms_domain" => "cms_domain",
        "cms_directory" => "cms_directory",
        "cms_template" => "cms_template",
        "cms_media" => "cms_media",
        "cms_chat" => "cms_chat",
        "cms_chat_line" => "cms_chat_line",
        "cms_component" => "cms_component",
        "cms_model" => "cms_model",
        "cms_content_link" => "cms_content_link",
        "cms_media_ref" => "cms_media_ref",
        "cms_campaign_cost" => "cms_campaign_cost",
        "crm_lead" => "crm_lead",
        "crm_customer" => "crm_customer",
        "crm_contact" => "crm_contact",
        "crm_contact_method" => "crm_contact_method",
        "crm_customer_contact" => "crm_customer_contact",
        "crm_customer_tag" => "crm_customer_tag",
        "crm_intent" => "crm_intent",
        "crm_opportunity" => "crm_opportunity",
        "crm_quote" => "crm_quote",
        "crm_quote_line" => "crm_quote_line",
        "crm_follow" => "crm_follow",
        "crm_follow_revision" => "crm_follow_revision",
        "crm_follow_plan" => "crm_follow_plan",
        "crm_assignment" => "crm_assignment",
        "crm_protection" => "crm_protection",
        "crm_collaborator" => "crm_collaborator",
        "crm_pool" => "crm_pool",
        "crm_route_rule" => "crm_route_rule",
        "crm_route_member" => "crm_route_member",
        "crm_tag" => "crm_tag",
        "crm_inquiry" => "crm_inquiry",
        "crm_conversion" => "crm_conversion",
        "crm_review" => "crm_review",
        "crm_pipeline" => "crm_pipeline",
        "crm_stage" => "crm_stage",
        "crm_opp_contact" => "crm_opp_contact",
        "crm_opp_product" => "crm_opp_product",
        "crm_stage_event" => "crm_stage_event",
        "crm_demo" => "crm_demo",
        "crm_demo_participant" => "crm_demo_participant",
        "crm_quote_delivery" => "crm_quote_delivery",
        "desk_todo" => "desk_todo",
        "sys_file" => "sys_file",
        "sys_upload" => "sys_upload",
        "pr_product" => "pr_product",
        "pr_edition" => "pr_edition",
        "ct_template" => "ct_template",
        "ct_contract" => "ct_contract",
        "ct_version" => "ct_version",
        "ct_line" => "ct_line",
        "ct_quote_use" => "ct_quote_use",
        "ct_party_sign" => "ct_party_sign",
        "ct_event" => "ct_event",
        "ct_change" => "ct_change",
        "ct_member" => "ct_member",
        "ct_disclosure" => "ct_disclosure",
        "ct_delivery_job" => "ct_delivery_job",
        "ct_effect_basis" => "ct_effect_basis",
        "pm_project" => "pm_project",
        "pm_scope" => "pm_scope",
        "pm_member" => "pm_member",
        "pm_template" => "pm_template",
        "pm_milestone" => "pm_milestone",
        "pm_requirement" => "pm_requirement",
        "pm_task" => "pm_task",
        "pm_dependency" => "pm_dependency",
        "pm_worklog" => "pm_worklog",
        "pm_risk" => "pm_risk",
        "pm_change" => "pm_change",
        "pm_defect" => "pm_defect",
        "pm_deployment" => "pm_deployment",
        "pm_delivery" => "pm_delivery",
        "pm_acceptance" => "pm_acceptance",
        "pm_handover" => "pm_handover",
        "pm_event" => "pm_event",
        "pm_accept_item" => "pm_accept_item",
        "svc_group" => "svc_group",
        "svc_shift" => "svc_shift",
        "svc_category" => "svc_category",
        "svc_incident" => "svc_incident",
        "svc_ticket" => "svc_ticket",
        "svc_scope" => "svc_scope",
        "svc_link" => "svc_link",
        "svc_assignment" => "svc_assignment",
        "svc_message" => "svc_message",
        "svc_attachment" => "svc_attachment",
        "svc_transition" => "svc_transition",
        "svc_sla_rule" => "svc_sla_rule",
        "svc_clock" => "svc_clock",
        "svc_pause" => "svc_pause",
        "svc_worklog" => "svc_worklog",
        "svc_remote" => "svc_remote",
        "svc_charge" => "svc_charge",
        "svc_solution" => "svc_solution",
        "svc_rating" => "svc_rating",
        "fin_period" => "fin_period",
        "fin_plan" => "fin_plan",
        "fin_trigger" => "fin_trigger",
        "fin_usage" => "fin_usage",
        "fin_receivable" => "fin_receivable",
        "fin_ar_line" => "fin_ar_line",
        "fin_adjustment" => "fin_adjustment",
        "fin_dunning" => "fin_dunning",
        "fin_bank_account" => "fin_bank_account",
        "fin_import" => "fin_import",
        "fin_receipt" => "fin_receipt",
        "fin_claim" => "fin_claim",
        "fin_allocation" => "fin_allocation",
        "fin_allocation_line" => "fin_allocation_line",
        "fin_refund" => "fin_refund",
        "fin_refund_payment" => "fin_refund_payment",
        "fin_bill_request" => "fin_bill_request",
        "fin_bill_item" => "fin_bill_item",
        "fin_invoice" => "fin_invoice",
        "fin_invoice_line" => "fin_invoice_line",
        "fin_statement" => "fin_statement",
        "fin_statement_line" => "fin_statement_line",
        "fin_dispute" => "fin_dispute",
        "fin_statement_action" => "fin_statement_action",
        "fin_account_profile" => "fin_account_profile",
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
            // B1-FE-05：主体档案本身是组织管理资源，不以自身 id 作为员工主体隔离键。
            t.entity_id = None;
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
        "org_position_role" => {
            let dept: Uuid =
                sqlx::query_scalar("SELECT dept_id FROM org_position_role WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.dept_id = Some(dept);
            t.dept_ancestors = dept_ancestors(pool, dept).await?;
            t.entity_id = sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT entity_id FROM org_dept WHERE id = $1",
            )
            .bind(dept)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .flatten();
        }
        "sys_profile" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_profile WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            // B1-FE-05：初始化档案属组织管理资源，默认主体切换不触发主体硬隔离。
            t.entity_id = None;
        }
        "session" => {
            let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>)>(
                "SELECT account_id, site_id, member_id FROM iam_session WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = Some(row.0);
            t.site_id = row.1;
            if let Some(emp) = employee_of_account(pool, row.0).await? {
                let ctx = employee_context(pool, emp, now).await?;
                t.owner_employee_id = Some(emp);
                t.dept_id = ctx.dept_id;
                t.dept_ancestors = ctx.ancestors;
                t.entity_id = ctx.entity_id;
            }
            if let Some(mid) = row.2 {
                let cid: Option<Uuid> =
                    sqlx::query_scalar("SELECT customer_id FROM iam_member WHERE id = $1")
                        .bind(mid)
                        .fetch_optional(pool)
                        .await
                        .map_err(ApiError::internal)?;
                t.customer_id = cid;
            }
        }
        "sys_audit" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT account_id, site_id, entity_id, customer_id FROM sys_audit WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = row.0;
            t.site_id = row.1;
            t.entity_id = row.2;
            t.customer_id = row.3;
        }
        "cms_page" => {
            let row = sqlx::query_as::<_, (Uuid,)>("SELECT site_id FROM cms_page WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(row.0);
        }
        "cms_page_version" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT p.site_id, v.author_id FROM cms_page_version v JOIN cms_page p ON p.id = v.page_id WHERE v.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(row.0);
            t.owner_employee_id = Some(row.1);
        }
        "cms_content" => {
            let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM cms_content WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(owner);
        }
        "cms_content_version" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Uuid)>(
                "SELECT site_id, author_id FROM cms_content_version WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = row.0;
            t.owner_employee_id = Some(row.1);
        }
        "cms_release" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT site_id, owner_id FROM cms_release WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(row.0);
            t.owner_employee_id = Some(row.1);
        }
        "cms_release_item" => {
            let site: Uuid = sqlx::query_scalar(
                "SELECT r.site_id FROM cms_release_item i JOIN cms_release r ON r.id = i.release_id WHERE i.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(site);
        }
        "cms_form" | "cms_submission" | "cms_campaign" | "cms_prompt" | "cms_visit_event"
        | "cms_seo_rule" | "cms_seo_issue" | "cms_domain" => {
            let sql = format!("SELECT site_id FROM {resource} WHERE id = $1");
            let site: Uuid = sqlx::query_scalar(&sql)
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(site);
        }
        "cms_directory" => {
            let row =
                sqlx::query_as::<_, (Uuid,)>("SELECT site_id FROM cms_directory WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(row.0);
        }
        "cms_template" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>)>(
                "SELECT site_id, owner_id FROM cms_template WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = row.0;
            t.owner_employee_id = row.1;
        }
        "cms_media" => {
            let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM cms_media WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(owner);
        }
        "cms_chat" => {
            let row = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
                "SELECT site_id, owner_id FROM cms_chat WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(row.0);
            t.owner_employee_id = row.1;
        }
        "cms_chat_line" => {
            let site: Uuid = sqlx::query_scalar(
                "SELECT c.site_id FROM cms_chat_line l JOIN cms_chat c ON c.id = l.chat_id WHERE l.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.site_id = Some(site);
        }
        "cms_component" | "cms_model" | "cms_content_link" | "cms_media_ref"
        | "cms_campaign_cost" => {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {resource} WHERE id = $1)");
            let exists: bool = sqlx::query_scalar(&sql)
                .bind(id)
                .fetch_one(pool)
                .await
                .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
        }
        "crm_lead" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, String)>(
                "SELECT owner_id, dept_id, assignment FROM crm_lead WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.dept_id = row.1;
            // B2-D-21：仅公海（pool）线索对已授权销售只读/列表共享（默认脱敏）；
            // 待分配（pending）是主管分配队列（01 §2.5、SM0201-2），不向普通销售共享，
            // 标记 unassigned 仅放行主管范围（self_and_subordinates）与管理员。
            if row.0.is_none() {
                match row.2.as_str() {
                    "pool" => t.shared = true,
                    "pending" => t.unassigned = true,
                    _ => {}
                }
            }
            if let Some(d) = row.1 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
        }
        "crm_customer" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, String)>(
                "SELECT owner_id, dept_id, ownership FROM crm_customer WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.dept_id = row.1;
            t.customer_id = Some(id);
            // 公海客户：读/列表对已授权销售可见；领取动作（sm0202-2-a01）允许销售认领，
            // 主管范围可管理公海客户分配与回收。
            if row.0.is_none() && row.2 == "pool" {
                t.shared = true;
                t.unassigned = true;
                t.claimable = true;
            }
            if let Some(d) = row.1 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            t.collaborator_employee_ids = sqlx::query_scalar(
                "SELECT employee_id FROM crm_collaborator WHERE customer_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2) AND revoked_at IS NULL",
            )
            .bind(id)
            .bind(now)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?;
        }
        "crm_contact" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT c.owner_id, c.dept_id, cc.customer_id FROM crm_contact ct LEFT JOIN crm_customer_contact cc ON cc.contact_id = ct.id LEFT JOIN crm_customer c ON c.id = cc.customer_id WHERE ct.id = $1 LIMIT 1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.dept_id = row.1;
            t.customer_id = row.2;
        }
        "crm_contact_method" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT c.owner_id, c.dept_id, cc.customer_id FROM crm_contact_method m JOIN crm_contact ct ON ct.id = m.contact_id LEFT JOIN crm_customer_contact cc ON cc.contact_id = ct.id LEFT JOIN crm_customer c ON c.id = cc.customer_id WHERE m.id = $1 LIMIT 1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.dept_id = row.1;
            t.customer_id = row.2;
        }
        "crm_customer_contact" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT cc.customer_id, c.owner_id, c.dept_id FROM crm_customer_contact cc JOIN crm_customer c ON c.id = cc.customer_id WHERE cc.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.customer_id = row.0;
            t.owner_employee_id = row.1;
            t.dept_id = row.2;
        }
        "crm_customer_tag" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT t.customer_id, c.owner_id, c.dept_id FROM crm_customer_tag t JOIN crm_customer c ON c.id = t.customer_id WHERE t.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.customer_id = row.0;
            t.owner_employee_id = row.1;
            t.dept_id = row.2;
        }
        "crm_intent" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT i.customer_id, c.owner_id, c.dept_id FROM crm_intent i LEFT JOIN crm_customer c ON c.id = i.customer_id WHERE i.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.customer_id = row.0;
            t.owner_employee_id = row.1;
            t.dept_id = row.2;
        }
        "crm_opportunity" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Uuid, Option<Uuid>)>(
                "SELECT o.owner_id, o.customer_id, c.dept_id FROM crm_opportunity o JOIN crm_customer c ON c.id = o.customer_id WHERE o.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = Some(row.1);
            t.dept_id = row.2;
            t.collaborator_employee_ids = sqlx::query_scalar(
                "SELECT employee_id FROM crm_collaborator WHERE opportunity_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2) AND revoked_at IS NULL",
            )
            .bind(id)
            .bind(now)
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?;
        }
        "crm_quote" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>)>(
                "SELECT q.seller_id, q.customer_id, c.dept_id FROM crm_quote q JOIN crm_customer c ON c.id = q.customer_id WHERE q.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(row.0);
            t.customer_id = Some(row.1);
            t.dept_id = row.2;
        }
        "crm_quote_line" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>)>(
                "SELECT q.seller_id, q.customer_id, c.dept_id FROM crm_quote_line l JOIN crm_quote q ON q.id = l.quote_id JOIN crm_customer c ON c.id = q.customer_id WHERE l.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(row.0);
            t.customer_id = Some(row.1);
            t.dept_id = row.2;
        }
        "crm_follow" => {
            let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT f.employee_id, f.lead_id, f.customer_id, c.dept_id FROM crm_follow f LEFT JOIN crm_customer c ON c.id = f.customer_id WHERE f.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(row.0);
            t.customer_id = row.2;
            t.dept_id = row.3;
            let _ = row.1;
        }
        "crm_follow_revision" => {
            let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>)>(
                "SELECT op_id, customer_id, dept_id FROM (SELECT r.operator_id AS op_id, f.employee_id, f.customer_id, c.dept_id FROM crm_follow_revision r JOIN crm_follow f ON f.id = r.follow_id LEFT JOIN crm_customer c ON c.id = f.customer_id WHERE r.id = $1) x",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(row.0);
            t.customer_id = row.1;
            t.dept_id = row.2;
        }
        "crm_follow_plan" => {
            let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT p.owner_id, p.lead_id, p.customer_id, c.dept_id FROM crm_follow_plan p LEFT JOIN crm_customer c ON c.id = p.customer_id WHERE p.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(row.0);
            t.customer_id = row.2;
            t.dept_id = row.3;
            let _ = row.1;
        }
        "crm_assignment" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT a.new_owner, a.lead_id, a.customer_id, c.dept_id FROM crm_assignment a LEFT JOIN crm_customer c ON c.id = a.customer_id WHERE a.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = row.2;
            t.dept_id = row.3;
            let _ = row.1;
        }
        "crm_protection" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT COALESCE(c.owner_id, l.owner_id), p.customer_id, p.lead_id, c.dept_id FROM crm_protection p LEFT JOIN crm_customer c ON c.id = p.customer_id LEFT JOIN crm_lead l ON l.id = p.lead_id WHERE p.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = row.1;
            t.dept_id = row.3;
            let _ = row.2;
        }
        "crm_collaborator" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT c.owner_id, col.customer_id, c.dept_id FROM crm_collaborator col LEFT JOIN crm_customer c ON c.id = col.customer_id WHERE col.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = row.1;
            t.dept_id = row.2;
        }
        // P1-3：共享 CRM 配置（公海池、销售流程/阶段、分配规则、标签）无个人归属，
        // 标记 shared 使 self_and_collab 角色可读/列表，写操作仍限管理者 all_authorized。
        "crm_pool" | "crm_pipeline" | "crm_stage" | "crm_route_rule" | "crm_route_member"
        | "crm_tag" => {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {resource} WHERE id = $1)");
            let exists: bool = sqlx::query_scalar(&sql)
                .bind(id)
                .fetch_one(pool)
                .await
                .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            t.shared = true;
        }
        // P1-3：复核单按申请人归属，并纳入来源/目标客户与线索的负责人及协作人，
        // 申请人、客户负责人与协作人可按 self_and_collab 读取/撤回；主管按 all_authorized 裁定。
        "crm_review" => {
            let row = sqlx::query_as::<
                _,
                (
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                ),
            >(
                r#"
                SELECT COALESCE(r.applicant_id, c.owner_id, l.owner_id, tc.owner_id, tl.owner_id),
                       COALESCE(r.customer_id, r.target_customer_id),
                       COALESCE(r.lead_id, r.target_lead_id),
                       COALESCE(c.dept_id, tc.dept_id, l.dept_id, tl.dept_id),
                       c.owner_id, l.owner_id, tc.owner_id, tl.owner_id
                FROM crm_review r
                LEFT JOIN crm_customer c ON c.id = r.customer_id
                LEFT JOIN crm_lead l ON l.id = r.lead_id
                LEFT JOIN crm_customer tc ON tc.id = r.target_customer_id
                LEFT JOIN crm_lead tl ON tl.id = r.target_lead_id
                WHERE r.id = $1
                "#,
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = row.1;
            t.dept_id = row.3;
            if let Some(d) = row.3 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            // P1-3：复核单按申请人归属，并纳入来源/目标客户与线索负责人及协作人。
            for owner in [row.4, row.5, row.6, row.7].into_iter().flatten() {
                if !t.collaborator_employee_ids.contains(&owner) {
                    t.collaborator_employee_ids.push(owner);
                }
            }
            attach_customer_collab(pool, &mut t, row.1, now).await?;
        }
        "crm_inquiry" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, String)>(
                "SELECT COALESCE(i.employee_id, c.owner_id, l.owner_id), i.customer_id, i.lead_id, COALESCE(c.dept_id, l.dept_id), i.employee_id, i.result
                 FROM crm_inquiry i
                 LEFT JOIN crm_customer c ON c.id = i.customer_id
                 LEFT JOIN crm_lead l ON l.id = i.lead_id
                 WHERE i.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = row.1;
            t.dept_id = row.3;
            if row.0.is_none() || row.5 == "review" {
                // 人工核实队列（review）为无主待处理事项，仅主管范围（self_and_subordinates）处理。
                t.unassigned = true;
            }
            if let Some(d) = row.3 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            if let Some(emp) = row.4 {
                t.collaborator_employee_ids.push(emp);
            }
            if let Some(lid) = row.2 {
                let lead_owner: Option<Uuid> =
                    sqlx::query_scalar("SELECT owner_id FROM crm_lead WHERE id = $1")
                        .bind(lid)
                        .fetch_optional(pool)
                        .await
                        .map_err(ApiError::internal)?
                        .flatten();
                if let Some(o) = lead_owner
                    && !t.collaborator_employee_ids.contains(&o)
                {
                    t.collaborator_employee_ids.push(o);
                }
            }
            attach_customer_collab(pool, &mut t, row.1, now).await?;
        }
        "crm_conversion" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT COALESCE(cv.employee_id, c.owner_id), cv.customer_id, cv.lead_id, COALESCE(c.dept_id, l.dept_id), cv.employee_id
                 FROM crm_conversion cv
                 LEFT JOIN crm_customer c ON c.id = cv.customer_id
                 LEFT JOIN crm_lead l ON l.id = cv.lead_id
                 WHERE cv.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = Some(row.1);
            t.dept_id = row.3;
            if let Some(d) = row.3 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            if let Some(emp) = row.4 {
                t.collaborator_employee_ids.push(emp);
            }
            attach_customer_collab(pool, &mut t, Some(row.1), now).await?;
        }
        "crm_demo" => {
            let row = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>, Option<Uuid>)>(
                "SELECT COALESCE(c.owner_id, l.owner_id, d.presenter_id), d.customer_id, d.lead_id, COALESCE(c.dept_id, l.dept_id), d.presenter_id,
                        (SELECT owner_id FROM crm_lead WHERE id = d.lead_id)
                 FROM crm_demo d
                 LEFT JOIN crm_customer c ON c.id = d.customer_id
                 LEFT JOIN crm_lead l ON l.id = d.lead_id
                 WHERE d.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = row.1;
            t.dept_id = row.3;
            if let Some(d) = row.3 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            for emp in [row.4, row.5].into_iter().flatten() {
                if !t.collaborator_employee_ids.contains(&emp) {
                    t.collaborator_employee_ids.push(emp);
                }
            }
            attach_customer_collab(pool, &mut t, row.1, now).await?;
        }
        "crm_demo_participant" => {
            let row = sqlx::query_as::<
                _,
                (
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                ),
            >(
                "SELECT p.employee_id, d.presenter_id, d.customer_id, c.owner_id,
                        (SELECT owner_id FROM crm_lead WHERE id = d.lead_id)
                 FROM crm_demo_participant p JOIN crm_demo d ON d.id = p.demo_id
                 LEFT JOIN crm_customer c ON c.id = d.customer_id
                 WHERE p.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0.or(row.1);
            t.customer_id = row.2;
            for emp in [row.0, row.1, row.3, row.4].into_iter().flatten() {
                if !t.collaborator_employee_ids.contains(&emp) {
                    t.collaborator_employee_ids.push(emp);
                }
            }
            attach_customer_collab(pool, &mut t, row.2, now).await?;
        }
        "crm_quote_delivery" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>)>(
                "SELECT q.seller_id, q.customer_id, c.dept_id
                 FROM crm_quote_delivery d JOIN crm_quote q ON q.id = d.quote_id
                 LEFT JOIN crm_customer c ON c.id = q.customer_id
                 WHERE d.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = Some(row.0);
            t.customer_id = Some(row.1);
            t.dept_id = row.2;
            if let Some(d) = row.2 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            attach_customer_collab(pool, &mut t, Some(row.1), now).await?;
        }
        "crm_opp_contact" | "crm_opp_product" | "crm_stage_event" => {
            let table = match resource {
                "crm_opp_contact" => "crm_opp_contact",
                "crm_opp_product" => "crm_opp_product",
                _ => "crm_stage_event",
            };
            let sql = format!(
                "SELECT o.owner_id, o.customer_id, c.dept_id FROM {table} x JOIN crm_opportunity o ON o.id = x.opportunity_id LEFT JOIN crm_customer c ON c.id = o.customer_id WHERE x.id = $1"
            );
            let row = sqlx::query_as::<_, (Option<Uuid>, Uuid, Option<Uuid>)>(&sql)
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.owner_employee_id = row.0;
            t.customer_id = Some(row.1);
            t.dept_id = row.2;
            if let Some(d) = row.2 {
                t.dept_ancestors = dept_ancestors(pool, d).await?;
            }
            attach_customer_collab(pool, &mut t, Some(row.1), now).await?;
        }
        "desk_todo" => {
            let row =
                sqlx::query_as::<_, (Uuid,)>("SELECT account_id FROM desk_todo WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = Some(row.0);
        }
        "sys_file" => {
            let owner: Option<Uuid> =
                sqlx::query_scalar("SELECT owner_id FROM sys_file WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = owner;
        }
        "sys_upload" => {
            let owner: Uuid = sqlx::query_scalar("SELECT owner_id FROM sys_upload WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.owner_account_id = Some(owner);
        }
        "pr_product" | "pr_edition" => {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {resource} WHERE id = $1)");
            let exists: bool = sqlx::query_scalar(&sql)
                .bind(id)
                .fetch_one(pool)
                .await
                .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
        }
        // B3 模块 03 合同管理：逐对象鉴权范围（主体、归属员工/部门、客户、协作人）
        "ct_template" => {
            let entity: Uuid =
                sqlx::query_scalar("SELECT entity_id FROM ct_template WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            t.entity_id = Some(entity);
            t.shared = true;
        }
        "ct_contract" => {
            fill_ct_contract_target(pool, &mut t, id, now).await?;
        }
        "ct_version" => {
            let cid: Uuid = sqlx::query_scalar("SELECT contract_id FROM ct_version WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_line" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_line l JOIN ct_version v ON v.id = l.version_id WHERE l.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_quote_use" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_quote_use u JOIN ct_line l ON l.id = u.line_id JOIN ct_version v ON v.id = l.version_id WHERE u.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_party_sign" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_party_sign s JOIN ct_version v ON v.id = s.version_id WHERE s.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_event" => {
            // 版本维度事件归属合同；模板维度事件（B3-QA-09，version_id 为空）归属模板主体
            let row: Option<(Option<Uuid>, Option<Uuid>)> =
                sqlx::query_as("SELECT version_id, template_id FROM ct_event WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?;
            let Some((vid, tid)) = row else {
                return Err(ApiError::not_found());
            };
            if let Some(vid) = vid {
                let cid: Uuid =
                    sqlx::query_scalar("SELECT contract_id FROM ct_version WHERE id = $1")
                        .bind(vid)
                        .fetch_optional(pool)
                        .await
                        .map_err(ApiError::internal)?
                        .ok_or_else(ApiError::not_found)?;
                fill_ct_contract_target(pool, &mut t, cid, now).await?;
            } else if let Some(tid) = tid {
                let entity: Uuid =
                    sqlx::query_scalar("SELECT entity_id FROM ct_template WHERE id = $1")
                        .bind(tid)
                        .fetch_optional(pool)
                        .await
                        .map_err(ApiError::internal)?
                        .ok_or_else(ApiError::not_found)?;
                t.entity_id = Some(entity);
                t.shared = true;
            } else {
                return Err(ApiError::not_found());
            }
        }
        "ct_change" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_change c JOIN ct_version v ON v.id = c.old_id WHERE c.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_member" => {
            let cid: Uuid = sqlx::query_scalar("SELECT contract_id FROM ct_member WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_disclosure" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_disclosure d JOIN ct_version v ON v.id = d.version_id WHERE d.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_delivery_job" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_delivery_job j JOIN ct_line l ON l.id = j.line_id JOIN ct_version v ON v.id = l.version_id WHERE j.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        "ct_effect_basis" => {
            let cid: Uuid = sqlx::query_scalar(
                "SELECT v.contract_id FROM ct_effect_basis b JOIN ct_version v ON v.id = b.version_id WHERE b.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_ct_contract_target(pool, &mut t, cid, now).await?;
        }
        // B3 S2 模块 04 项目交付：逐对象鉴权范围（主体、客户、项目经理/责任人、项目成员与合同协作人）
        "pm_template" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pm_template WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            t.shared = true;
        }
        "pm_project" => {
            fill_pm_project_target(pool, &mut t, id, now).await?;
        }
        "pm_scope" => {
            let pid: Uuid = sqlx::query_scalar("SELECT project_id FROM pm_scope WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_member" => {
            let pid: Uuid = sqlx::query_scalar("SELECT project_id FROM pm_member WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_milestone" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, owner_id FROM pm_milestone WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            if !t.collaborator_employee_ids.contains(&row.1) {
                t.collaborator_employee_ids.push(row.1);
            }
        }
        "pm_requirement" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, author_id FROM pm_requirement WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            if !t.collaborator_account_ids.contains(&row.1) {
                t.collaborator_account_ids.push(row.1);
            }
        }
        "pm_task" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, owner_id FROM pm_task WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            t.owner_employee_id = Some(row.1);
        }
        "pm_dependency" => {
            let pid: Uuid = sqlx::query_scalar(
                "SELECT t.project_id FROM pm_dependency d JOIN pm_task t ON t.id = d.task_id WHERE d.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_worklog" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT t.project_id, w.employee_id FROM pm_worklog w JOIN pm_task t ON t.id = w.task_id WHERE w.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            t.owner_employee_id = Some(row.1);
        }
        "pm_risk" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, owner_id FROM pm_risk WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            if !t.collaborator_employee_ids.contains(&row.1) {
                t.collaborator_employee_ids.push(row.1);
            }
        }
        "pm_change" => {
            let pid: Uuid = sqlx::query_scalar("SELECT project_id FROM pm_change WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_defect" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, owner_id FROM pm_defect WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            t.owner_employee_id = Some(row.1);
        }
        "pm_deployment" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, operator_id FROM pm_deployment WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            if !t.collaborator_employee_ids.contains(&row.1) {
                t.collaborator_employee_ids.push(row.1);
            }
        }
        "pm_delivery" => {
            let pid: Uuid = sqlx::query_scalar("SELECT project_id FROM pm_delivery WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_acceptance" => {
            let pid: Uuid =
                sqlx::query_scalar("SELECT project_id FROM pm_acceptance WHERE id = $1")
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_handover" => {
            let pid: Uuid = sqlx::query_scalar("SELECT project_id FROM pm_handover WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "pm_event" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT project_id, actor_id FROM pm_event WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, row.0, now).await?;
            if !t.collaborator_account_ids.contains(&row.1) {
                t.collaborator_account_ids.push(row.1);
            }
        }
        "pm_accept_item" => {
            let pid: Uuid = sqlx::query_scalar(
                "SELECT a.project_id FROM pm_accept_item i JOIN pm_acceptance a ON a.id = i.acceptance_id WHERE i.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_pm_project_target(pool, &mut t, pid, now).await?;
        }
        "svc_group" => {
            let row = sqlx::query_as::<_, (Uuid, Uuid, Uuid)>(
                "SELECT dept_id, lead_id, calendar_id FROM svc_group WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.shared = true;
            t.dept_id = Some(row.0);
            t.dept_ancestors = dept_ancestors(pool, row.0).await.unwrap_or_default();
            t.owner_employee_id = Some(row.1);
        }
        "svc_shift" => {
            let gid: Uuid = sqlx::query_scalar("SELECT group_id FROM svc_shift WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            let dept: Option<Uuid> =
                sqlx::query_scalar("SELECT dept_id FROM svc_group WHERE id = $1")
                    .bind(gid)
                    .fetch_optional(pool)
                    .await
                    .map_err(ApiError::internal)?
                    .flatten();
            t.shared = true;
            t.dept_id = dept;
        }
        "svc_category" => {
            let row = sqlx::query_as::<_, (Option<Uuid>,)>(
                "SELECT group_id FROM svc_category WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            t.shared = true;
            if let Some(gid) = row.0 {
                let dept: Option<Uuid> =
                    sqlx::query_scalar("SELECT dept_id FROM svc_group WHERE id = $1")
                        .bind(gid)
                        .fetch_optional(pool)
                        .await
                        .map_err(ApiError::internal)?
                        .flatten();
                t.dept_id = dept;
            }
        }
        "svc_incident" => {
            let lead: Uuid = sqlx::query_scalar("SELECT lead_id FROM svc_incident WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            t.shared = true;
            t.owner_employee_id = Some(lead);
        }
        "svc_sla_rule" => {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM svc_sla_rule WHERE id = $1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(ApiError::internal)?;
            if !exists {
                return Err(ApiError::not_found());
            }
            t.shared = true;
        }
        "svc_ticket" => fill_svc_ticket_target(pool, &mut t, id, now).await?,
        "svc_scope" | "svc_link" | "svc_assignment" | "svc_message" | "svc_attachment"
        | "svc_transition" | "svc_clock" | "svc_worklog" | "svc_remote" | "svc_charge"
        | "svc_solution" => {
            let table = match resource {
                "svc_scope" => "svc_scope",
                "svc_link" => "svc_link",
                "svc_assignment" => "svc_assignment",
                "svc_message" => "svc_message",
                "svc_attachment" => "svc_attachment",
                "svc_transition" => "svc_transition",
                "svc_clock" => "svc_clock",
                "svc_worklog" => "svc_worklog",
                "svc_remote" => "svc_remote",
                "svc_charge" => "svc_charge",
                _ => "svc_solution",
            };
            let sql = format!("SELECT ticket_id FROM {table} WHERE id = $1");
            let tid: Uuid = sqlx::query_scalar(&sql)
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(ApiError::not_found)?;
            fill_svc_ticket_target(pool, &mut t, tid, now).await?;
        }
        "svc_pause" => {
            let tid: Uuid = sqlx::query_scalar(
                "SELECT c.ticket_id FROM svc_pause p JOIN svc_clock c ON c.id = p.clock_id WHERE p.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_svc_ticket_target(pool, &mut t, tid, now).await?;
        }
        "svc_rating" => {
            let tid: Uuid = sqlx::query_scalar(
                "SELECT s.ticket_id FROM svc_rating r JOIN svc_solution s ON s.id = r.solution_id WHERE r.id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
            fill_svc_ticket_target(pool, &mut t, tid, now).await?;
        }
        r if r.starts_with("fin_") => fill_fin_target(pool, &mut t, r, id, now).await?,
        _ => return Err(ApiError::not_found()),
    }
    Ok(t)
}

/// B4 财务：按表归属链路填充主体/客户/负责人/协办范围（§11.5.5）。
async fn fill_fin_target(
    pool: &PgPool,
    t: &mut TargetObject,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    // 返回 (entity_id, customer_id, owner_employee_id)；对象不存在时返回 NotFound。
    let row: Option<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = match resource {
        "fin_period" => {
            sqlx::query_as("SELECT entity_id, NULL::uuid, NULL::uuid FROM fin_period WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .map(|(e, c, o): (Uuid, Option<Uuid>, Option<Uuid>)| (Some(e), c, o))
        }
        "fin_plan" => sqlx::query_as(
            "SELECT entity_id, customer_id, owner_id FROM fin_plan WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Uuid)| (Some(e), Some(c), Some(o))),
        "fin_trigger" => sqlx::query_as(
            "SELECT p.entity_id, p.customer_id, p.owner_id FROM fin_trigger t JOIN fin_plan p ON p.id = t.plan_id WHERE t.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Uuid)| (Some(e), Some(c), Some(o))),
        "fin_usage" => sqlx::query_as(
            "SELECT c.entity_id, c.customer_id, c.owner_id FROM fin_usage u JOIN ct_line l ON l.id = u.line_id JOIN ct_version v ON v.id = l.version_id JOIN ct_contract c ON c.id = v.contract_id WHERE u.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_receivable" => sqlx::query_as(
            "SELECT p.entity_id, p.customer_id, p.owner_id FROM fin_receivable r JOIN fin_plan p ON p.id = r.plan_id WHERE r.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Uuid)| (Some(e), Some(c), Some(o))),
        "fin_ar_line" => sqlx::query_as(
            "SELECT p.entity_id, p.customer_id, p.owner_id FROM fin_ar_line l JOIN fin_receivable r ON r.id = l.ar_id JOIN fin_plan p ON p.id = r.plan_id WHERE l.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Uuid)| (Some(e), Some(c), Some(o))),
        "fin_adjustment" => sqlx::query_as(
            "SELECT p.entity_id, p.customer_id, p.owner_id FROM fin_adjustment a JOIN fin_ar_line l ON l.id = a.ar_line_id JOIN fin_receivable r ON r.id = l.ar_id JOIN fin_plan p ON p.id = r.plan_id WHERE a.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Uuid)| (Some(e), Some(c), Some(o))),
        "fin_dunning" => sqlx::query_as(
            "SELECT p.entity_id, p.customer_id, p.owner_id FROM fin_dunning d JOIN fin_receivable r ON r.id = d.ar_id JOIN fin_plan p ON p.id = r.plan_id WHERE d.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Uuid)| (Some(e), Some(c), Some(o))),
        "fin_bank_account" => {
            sqlx::query_as("SELECT entity_id, NULL::uuid, NULL::uuid FROM fin_bank_account WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(ApiError::internal)?
                .map(|(e, c, o): (Uuid, Option<Uuid>, Option<Uuid>)| (Some(e), c, o))
        }
        "fin_import" => sqlx::query_as(
            "SELECT a.entity_id, NULL::uuid, i.operator_id FROM fin_import i JOIN fin_bank_account a ON a.id = i.account_id WHERE i.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Option<Uuid>, Uuid)| (Some(e), c, Some(o))),
        "fin_receipt" => sqlx::query_as(
            r#"
            SELECT a.entity_id,
                   lc.customer_id,
                   COALESCE(cu.owner_id, r.operator_id)
            FROM fin_receipt r
            JOIN fin_bank_account a ON a.id = r.account_id
            LEFT JOIN LATERAL (
                SELECT c.customer_id
                FROM fin_claim c
                WHERE c.receipt_id = r.id
                ORDER BY (c.status = 'approved') DESC, c.created_at DESC, c.id DESC
                LIMIT 1
            ) lc ON TRUE
            LEFT JOIN crm_customer cu ON cu.id = lc.customer_id
            WHERE r.id = $1
            "#,
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Option<Uuid>, Option<Uuid>)| (Some(e), c, o)),
        "fin_claim" => sqlx::query_as(
            "SELECT a.entity_id, c.customer_id, COALESCE(cu.owner_id, c.applicant_id) FROM fin_claim c JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id WHERE c.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_allocation" => sqlx::query_as(
            "SELECT a.entity_id, c.customer_id, COALESCE(cu.owner_id, c.applicant_id) FROM fin_allocation al JOIN fin_claim c ON c.id = al.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id WHERE al.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_allocation_line" => sqlx::query_as(
            "SELECT a.entity_id, c.customer_id, COALESCE(cu.owner_id, c.applicant_id) FROM fin_allocation_line l JOIN fin_allocation al ON al.id = l.allocation_id JOIN fin_claim c ON c.id = al.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id WHERE l.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_account_profile" => sqlx::query_as(
            "SELECT a.entity_id, NULL::uuid, NULL::uuid FROM fin_account_profile p JOIN fin_bank_account a ON a.id = p.account_id WHERE p.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Option<Uuid>, Option<Uuid>)| (Some(e), c, o)),
        // S2/S3 表（本轮仅建表，不挂载接口）：仍提供归属加载供跨批引用与后续接入。
        "fin_refund" => sqlx::query_as(
            "SELECT a.entity_id, c.customer_id, COALESCE(cu.owner_id, rf.applicant_id) FROM fin_refund rf JOIN fin_claim c ON c.id = rf.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id WHERE rf.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_refund_payment" => sqlx::query_as(
            "SELECT a.entity_id, c.customer_id, COALESCE(cu.owner_id, rf.applicant_id) FROM fin_refund_payment rp JOIN fin_refund rf ON rf.id = rp.refund_id JOIN fin_claim c ON c.id = rf.claim_id JOIN fin_receipt r ON r.id = c.receipt_id JOIN fin_bank_account a ON a.id = r.account_id LEFT JOIN crm_customer cu ON cu.id = c.customer_id WHERE rp.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_bill_request" => sqlx::query_as(
            "SELECT b.entity_id, b.customer_id, cu.owner_id FROM fin_bill_request b LEFT JOIN crm_customer cu ON cu.id = b.customer_id WHERE b.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_bill_item" => sqlx::query_as(
            "SELECT b.entity_id, b.customer_id, cu.owner_id FROM fin_bill_item i JOIN fin_bill_request b ON b.id = i.request_id LEFT JOIN crm_customer cu ON cu.id = b.customer_id WHERE i.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_invoice" => sqlx::query_as(
            "SELECT i.entity_id, b.customer_id, cu.owner_id FROM fin_invoice i JOIN fin_bill_request b ON b.id = i.request_id LEFT JOIN crm_customer cu ON cu.id = b.customer_id WHERE i.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_invoice_line" => sqlx::query_as(
            "SELECT i.entity_id, b.customer_id, cu.owner_id FROM fin_invoice_line l JOIN fin_invoice i ON i.id = l.invoice_id JOIN fin_bill_request b ON b.id = i.request_id LEFT JOIN crm_customer cu ON cu.id = b.customer_id WHERE l.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_statement" => sqlx::query_as(
            "SELECT s.entity_id, s.customer_id, cu.owner_id FROM fin_statement s LEFT JOIN crm_customer cu ON cu.id = s.customer_id WHERE s.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_statement_line" => sqlx::query_as(
            "SELECT s.entity_id, s.customer_id, cu.owner_id FROM fin_statement_line l JOIN fin_statement s ON s.id = l.statement_id LEFT JOIN crm_customer cu ON cu.id = s.customer_id WHERE l.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_dispute" => sqlx::query_as(
            "SELECT s.entity_id, s.customer_id, cu.owner_id FROM fin_dispute d JOIN fin_statement_line l ON l.id = d.line_id JOIN fin_statement s ON s.id = l.statement_id LEFT JOIN crm_customer cu ON cu.id = s.customer_id WHERE d.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        "fin_statement_action" => sqlx::query_as(
            "SELECT s.entity_id, s.customer_id, cu.owner_id FROM fin_statement_action a JOIN fin_statement s ON s.id = a.statement_id LEFT JOIN crm_customer cu ON cu.id = s.customer_id WHERE a.id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .map(|(e, c, o): (Uuid, Uuid, Option<Uuid>)| (Some(e), Some(c), o)),
        _ => None,
    };
    let Some((entity_id, customer_id, owner_employee_id)) = row else {
        return Err(ApiError::not_found());
    };
    t.entity_id = entity_id;
    t.customer_id = customer_id;
    t.owner_employee_id = owner_employee_id;
    if let Some(cid) = customer_id {
        t.collaborator_employee_ids = sqlx::query_scalar(
            "SELECT employee_id FROM crm_collaborator WHERE customer_id = $1 AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2) AND revoked_at IS NULL",
        )
        .bind(cid)
        .bind(now)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?;
        t.dept_id = sqlx::query_scalar("SELECT dept_id FROM crm_customer WHERE id = $1")
            .bind(cid)
            .fetch_optional(pool)
            .await
            .map_err(ApiError::internal)?
            .flatten();
    }
    Ok(())
}

/// B3 S3：按工单归属填充对象范围（客户/站点/主办/组/协办/主体）。
async fn fill_svc_ticket_target(
    pool: &PgPool,
    t: &mut TargetObject,
    ticket_id: Uuid,
    _now: DateTime<Utc>,
) -> AppResult<()> {
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, Option<Uuid>, Option<Uuid>, Uuid)>(
        "SELECT customer_id, site_id, owner_id, group_id, submitter_id FROM svc_ticket WHERE id = $1",
    )
    .bind(ticket_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (customer_id, site_id, owner_id, group_id, submitter_id) = row;
    t.customer_id = Some(customer_id);
    t.site_id = site_id;
    t.owner_employee_id = owner_id;
    if let Some(owner) = owner_id
        && !t.collaborator_employee_ids.contains(&owner)
    {
        t.collaborator_employee_ids.push(owner);
    }
    if !t.collaborator_account_ids.contains(&submitter_id) {
        t.collaborator_account_ids.push(submitter_id);
    }
    if let Some(gid) = group_id
        && let Ok((dept, lead)) = sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT dept_id, lead_id FROM svc_group WHERE id = $1",
        )
        .bind(gid)
        .fetch_one(pool)
        .await
    {
        t.dept_id = Some(dept);
        t.dept_ancestors = dept_ancestors(pool, dept).await.unwrap_or_default();
        if !t.collaborator_employee_ids.contains(&lead) {
            t.collaborator_employee_ids.push(lead);
        }
    }
    let assignees: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT employee_id FROM svc_assignment WHERE ticket_id = $1 AND status IN ('pending', 'accepted')",
    )
    .bind(ticket_id)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    for emp in assignees {
        if !t.collaborator_employee_ids.contains(&emp) {
            t.collaborator_employee_ids.push(emp);
        }
    }
    let linked_entity: Option<Uuid> = sqlx::query_scalar(
        "SELECT c.entity_id FROM svc_scope s JOIN ct_contract c ON c.id = s.contract_id WHERE s.ticket_id = $1 AND c.entity_id IS NOT NULL ORDER BY s.revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?;
    let entity = if linked_entity.is_some() {
        linked_entity
    } else {
        sqlx::query_scalar(
            "SELECT entity_id FROM ct_contract WHERE customer_id = $1 AND entity_id IS NOT NULL ORDER BY created_at DESC LIMIT 1",
        )
        .bind(customer_id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
    };
    t.entity_id = entity;
    Ok(())
}

/// B1-R13：按有效规则与业务协作为员工填充可访问客户清单（不在登录路径做额外查询）。
async fn with_allowed_customers(
    pool: &PgPool,
    principal: &Principal,
    rules: &[hope_core::EffectiveRule],
    now: DateTime<Utc>,
) -> Principal {
    let mut p = principal.clone();
    if p.realm != Realm::Staff {
        return p;
    }
    let mut ids = Vec::new();
    for r in rules {
        if r.effect == Effect::Allow && r.starts_at <= now && r.ends_at.is_none_or(|e| e > now) {
            for cid in &r.scope_spec.customer_ids {
                if !ids.contains(cid) {
                    ids.push(*cid);
                }
            }
        }
    }
    if let Some(emp) = p.employee_id
        && let Ok(mut collab) = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT DISTINCT customer_id FROM crm_collaborator
            WHERE employee_id = $1 AND customer_id IS NOT NULL
              AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
              AND revoked_at IS NULL
            "#,
        )
        .bind(emp)
        .bind(now)
        .fetch_all(pool)
        .await
    {
        for cid in collab.drain(..) {
            if !ids.contains(&cid) {
                ids.push(cid);
            }
        }
    }
    p.allowed_customer_ids = ids;
    p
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
    let effective = with_allowed_customers(pool, principal, &rules, now).await;
    Ok(evaluate(&effective, &rules, target, resource, action, now))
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
            .with_origin("api")
            .with_scope(
                target.site_id.or(principal.site_id),
                target.entity_id.or(principal.entity_id),
                target.customer_id.or(principal.customer_id),
            ),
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
        "iam_session" | "session" => "iam_session",
        "sys_entity" => "sys_entity",
        "cms_site" => "cms_site",
        "sys_setting" => "sys_setting",
        "sys_dict_item" => "sys_dict_item",
        "sys_calendar" => "sys_calendar",
        "sys_calendar_day" => "sys_calendar_day",
        "org_position_role" => "org_position_role",
        "sys_profile" => "sys_profile",
        "sys_audit" => "sys_audit",
        "cms_domain" => "cms_domain",
        "cms_page" => "cms_page",
        "cms_component" => "cms_component",
        "cms_template" => "cms_template",
        "cms_page_version" => "cms_page_version",
        "cms_directory" => "cms_directory",
        "cms_content" => "cms_content",
        "cms_model" => "cms_model",
        "cms_content_version" => "cms_content_version",
        "cms_content_link" => "cms_content_link",
        "cms_release" => "cms_release",
        "cms_release_item" => "cms_release_item",
        "cms_media" => "cms_media",
        "cms_media_ref" => "cms_media_ref",
        "cms_form" => "cms_form",
        "cms_campaign" => "cms_campaign",
        "cms_prompt" => "cms_prompt",
        "cms_submission" => "cms_submission",
        "cms_visit_event" => "cms_visit_event",
        "cms_seo_rule" => "cms_seo_rule",
        "cms_seo_issue" => "cms_seo_issue",
        "cms_chat" => "cms_chat",
        "cms_chat_line" => "cms_chat_line",
        "cms_campaign_cost" => "cms_campaign_cost",
        "crm_lead" => "crm_lead",
        "crm_customer" => "crm_customer",
        "crm_contact" => "crm_contact",
        "crm_contact_method" => "crm_contact_method",
        "crm_customer_contact" => "crm_customer_contact",
        "crm_tag" => "crm_tag",
        "crm_customer_tag" => "crm_customer_tag",
        "crm_intent" => "crm_intent",
        "crm_inquiry" => "crm_inquiry",
        "crm_conversion" => "crm_conversion",
        "crm_pool" => "crm_pool",
        "crm_route_rule" => "crm_route_rule",
        "crm_route_member" => "crm_route_member",
        "crm_assignment" => "crm_assignment",
        "crm_protection" => "crm_protection",
        "crm_review" => "crm_review",
        "crm_collaborator" => "crm_collaborator",
        "crm_follow" => "crm_follow",
        "crm_follow_revision" => "crm_follow_revision",
        "crm_follow_plan" => "crm_follow_plan",
        "crm_pipeline" => "crm_pipeline",
        "crm_stage" => "crm_stage",
        "crm_opportunity" => "crm_opportunity",
        "crm_opp_contact" => "crm_opp_contact",
        "crm_opp_product" => "crm_opp_product",
        "crm_stage_event" => "crm_stage_event",
        "crm_demo" => "crm_demo",
        "crm_quote" => "crm_quote",
        "crm_quote_line" => "crm_quote_line",
        "crm_demo_participant" => "crm_demo_participant",
        "crm_quote_delivery" => "crm_quote_delivery",
        "desk_todo" => "desk_todo",
        "pr_product" => "pr_product",
        "pr_edition" => "pr_edition",
        "sys_file" => "sys_file",
        "sys_upload" => "sys_upload",
        "ct_template" => "ct_template",
        "ct_contract" => "ct_contract",
        "ct_version" => "ct_version",
        "ct_line" => "ct_line",
        "ct_quote_use" => "ct_quote_use",
        "ct_party_sign" => "ct_party_sign",
        "ct_event" => "ct_event",
        "ct_change" => "ct_change",
        "ct_member" => "ct_member",
        "ct_disclosure" => "ct_disclosure",
        "ct_delivery_job" => "ct_delivery_job",
        "ct_effect_basis" => "ct_effect_basis",
        "pm_project" => "pm_project",
        "pm_scope" => "pm_scope",
        "pm_member" => "pm_member",
        "pm_template" => "pm_template",
        "pm_milestone" => "pm_milestone",
        "pm_requirement" => "pm_requirement",
        "pm_task" => "pm_task",
        "pm_dependency" => "pm_dependency",
        "pm_worklog" => "pm_worklog",
        "pm_risk" => "pm_risk",
        "pm_change" => "pm_change",
        "pm_defect" => "pm_defect",
        "pm_deployment" => "pm_deployment",
        "pm_delivery" => "pm_delivery",
        "pm_acceptance" => "pm_acceptance",
        "pm_handover" => "pm_handover",
        "pm_event" => "pm_event",
        "pm_accept_item" => "pm_accept_item",
        "svc_group" => "svc_group",
        "svc_shift" => "svc_shift",
        "svc_category" => "svc_category",
        "svc_incident" => "svc_incident",
        "svc_ticket" => "svc_ticket",
        "svc_scope" => "svc_scope",
        "svc_link" => "svc_link",
        "svc_assignment" => "svc_assignment",
        "svc_message" => "svc_message",
        "svc_attachment" => "svc_attachment",
        "svc_transition" => "svc_transition",
        "svc_sla_rule" => "svc_sla_rule",
        "svc_clock" => "svc_clock",
        "svc_pause" => "svc_pause",
        "svc_worklog" => "svc_worklog",
        "svc_remote" => "svc_remote",
        "svc_charge" => "svc_charge",
        "svc_solution" => "svc_solution",
        "svc_rating" => "svc_rating",
        "fin_period" => "fin_period",
        "fin_plan" => "fin_plan",
        "fin_trigger" => "fin_trigger",
        "fin_usage" => "fin_usage",
        "fin_receivable" => "fin_receivable",
        "fin_ar_line" => "fin_ar_line",
        "fin_adjustment" => "fin_adjustment",
        "fin_dunning" => "fin_dunning",
        "fin_bank_account" => "fin_bank_account",
        "fin_import" => "fin_import",
        "fin_receipt" => "fin_receipt",
        "fin_claim" => "fin_claim",
        "fin_allocation" => "fin_allocation",
        "fin_allocation_line" => "fin_allocation_line",
        "fin_refund" => "fin_refund",
        "fin_refund_payment" => "fin_refund_payment",
        "fin_bill_request" => "fin_bill_request",
        "fin_bill_item" => "fin_bill_item",
        "fin_invoice" => "fin_invoice",
        "fin_invoice_line" => "fin_invoice_line",
        "fin_statement" => "fin_statement",
        "fin_statement_line" => "fin_statement_line",
        "fin_dispute" => "fin_dispute",
        "fin_statement_action" => "fin_statement_action",
        "fin_account_profile" => "fin_account_profile",
        _ => return None,
    })
}

/// 记录表的授权资源映射：日历例外日与岗位角色配置归属其主资源（B1-FE-04/06）。
fn authz_resource_for(resource: &str) -> &str {
    match resource {
        "sys_calendar_day" => "sys_calendar",
        "org_position_role" => "org_position",
        other => other,
    }
}

pub async fn list_records(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<Vec<Value>> {
    let table = table_for_resource(resource).ok_or_else(ApiError::not_found)?;
    let authz_resource = authz_resource_for(resource);
    let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
    let has_any = rules.iter().any(|r| {
        r.effect == Effect::Allow
            && (r.resource == "*" || r.resource == authz_resource)
            && (r.action == "*" || r.action == action)
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    });
    if !has_any {
        return Err(ApiError::forbidden("无列表访问权限"));
    }
    let effective = with_allowed_customers(pool, principal, &rules, now).await;
    // 先取全量候选再逐对象鉴权，避免 LIMIT 截断导致可见记录缺失（B1-QA-16）。
    let sql =
        format!("SELECT to_jsonb(t) AS row FROM {table} t ORDER BY t.updated_at DESC, t.id DESC");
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
        let target = match load_target(pool, resource, id, now).await {
            Ok(t) => t,
            Err(_) => continue,
        };
        let decision = evaluate(&effective, &rules, &target, authz_resource, action, now);
        if decision.allowed {
            hope_db::replay::scrub_public(&mut value);
            apply_field_modes(&mut value, &decision.fields);
            if resource == "crm_contact_method" {
                // P1-4：联系人方式行的 value 属联系方式，按字段策略默认掩码，不输出明文。
                apply_contact_method_modes(&mut value, &decision.fields);
            }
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
    let authz_resource = authz_resource_for(resource);
    let target = load_target(pool, resource, id, now).await?;
    let decision = authorize_or_deny(
        pool,
        trace_key,
        principal,
        &target,
        authz_resource,
        action,
        now,
    )
    .await?;
    let sql = format!("SELECT to_jsonb(t) AS row FROM {table} t WHERE t.id = $1");
    let row = sqlx::query(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?;
    let mut value: Value = row.try_get("row").map_err(ApiError::internal)?;
    hope_db::replay::scrub_public(&mut value);
    apply_field_modes(&mut value, &decision.fields);
    if resource == "crm_contact_method" {
        // P1-4：联系人方式行的 value 属联系方式，按字段策略默认掩码，不输出明文。
        apply_contact_method_modes(&mut value, &decision.fields);
    }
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
    let effective = with_allowed_customers(pool, &principal, &rules, now).await;
    let target = load_target(pool, &input.resource, input.object_id, now).await?;
    let decision = evaluate(
        &effective,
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
    let scoped = ctx.scoped_site(id);
    write_audit(
        tx,
        &scoped,
        "cms_site.create",
        "cms_site",
        Some(id),
        None,
        Some(json!({
            "code": input.code.trim(),
            "name": input.name.trim(),
            "company": input.company.trim(),
            "contacts": redacted_for_audit(&input.contacts),
            "seo": redacted_for_audit(&input.seo),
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
    let row = sqlx::query_as::<_, (String, String, i64, String, Value, Value)>(
        "SELECT name, company, row_version, status, contacts, seo FROM cms_site WHERE id = $1 FOR UPDATE",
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
    let new_contacts = input.contacts.clone().unwrap_or_else(|| row.4.clone());
    let new_seo = input.seo.clone().unwrap_or_else(|| row.5.clone());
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
    let scoped = ctx.scoped_site(id);
    write_audit(
        tx,
        &scoped,
        "cms_site.update",
        "cms_site",
        Some(id),
        Some(json!({
            "name": row.0,
            "company": row.1,
            "contacts": redacted_for_audit(&row.4),
            "seo": redacted_for_audit(&row.5)
        })),
        Some(json!({
            "name": new_name,
            "company": new_company,
            "contacts": redacted_for_audit(&new_contacts),
            "seo": redacted_for_audit(&new_seo)
        })),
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
    let scoped = ctx.scoped_site(id);
    write_audit(
        tx,
        &scoped,
        "cms_site.branding",
        "cms_site",
        Some(id),
        Some(json!({"branding": redacted_for_audit(&row.0), "portal_policy": redacted_for_audit(&row.1)})),
        Some(json!({"branding": redacted_for_audit(&input.branding), "portal_policy": redacted_for_audit(&input.portal_policy)})),
    )
    .await?;
    Ok((id, new_version))
}

/// 站点状态机：按动作编码精确匹配 SM0101-1 边（A01/A02/A03 启用、A04 维护、A05/A06 停用、A07/A08 回收、A09 恢复）。
pub async fn transition_site(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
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
    let transition = find_transition(&SM0101_1, &row.0, action_code)
        .ok_or_else(|| ApiError::state_conflict("01_000_STATE", "当前状态无适用状态转换"))?;
    if transition.to == "active" && (row.2.trim().is_empty() || row.3.trim().is_empty()) {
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
    let scoped = ctx.scoped_site(id);
    let audit_id = write_audit(
        tx,
        &scoped,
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

/// G08/API-09-087：客户仅本人全部有效成员关系与站点授权交集；员工仅返回授权站点（会话绑定站点时进一步收窄）。
pub async fn contexts(
    pool: &PgPool,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<Vec<Value>> {
    match principal.realm {
        Realm::Customer => {
            let rows = sqlx::query_as::<_, (Uuid, Uuid, String, Uuid, String)>(
                r#"
                SELECT m.id, m.customer_id, s.company, s.id, s.code
                FROM iam_member m
                JOIN iam_member_site ms ON ms.member_id = m.id
                JOIN cms_site s ON s.id = ms.site_id
                WHERE m.account_id = $1 AND m.state = 'active'
                  AND (m.ends_at IS NULL OR m.ends_at > $2)
                  AND ms.starts_at <= $2 AND (ms.ends_at IS NULL OR ms.ends_at > $2)
                  AND s.status NOT IN ('disabled', 'recycled')
                ORDER BY s.name ASC, m.id ASC
                "#,
            )
            .bind(principal.account_id)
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
                        "current": principal.site_id == Some(sid) && principal.member_id == Some(mid)
                    })
                })
                .collect())
        }
        Realm::Staff => {
            let rules = load_rules(pool, principal.account_id, principal.member_id, now).await?;
            let mut allow_all = false;
            let mut allowed_sites: Vec<Uuid> = Vec::new();
            for r in &rules {
                if r.effect != Effect::Allow
                    || r.starts_at > now
                    || r.ends_at.is_some_and(|e| e <= now)
                {
                    continue;
                }
                let resource_ok =
                    r.resource == "*" || r.resource == "cms_site" || r.resource == "portal";
                let action_ok =
                    r.action == "*" || matches!(r.action.as_str(), "list" | "read" | "contexts");
                if !resource_ok || !action_ok {
                    continue;
                }
                if !r.scope_spec.site_ids.is_empty() {
                    allowed_sites.extend(r.scope_spec.site_ids.iter().copied());
                } else if r.scope_kind == ScopeKind::AllAuthorized
                    && r.scope_spec.entity_ids.is_empty()
                    && r.scope_spec.dept_ids.is_empty()
                    && r.scope_spec.employee_ids.is_empty()
                    && r.scope_spec.customer_ids.is_empty()
                {
                    allow_all = true;
                }
            }
            let rows = sqlx::query_as::<_, (Uuid, String, String, String)>(
                "SELECT id, code, name, company FROM cms_site WHERE status NOT IN ('recycled') ORDER BY name ASC",
            )
            .fetch_all(pool)
            .await
            .map_err(ApiError::internal)?;
            Ok(rows
                .into_iter()
                .filter(|(sid, _, _, _)| {
                    if let Some(session_site) = principal.site_id
                        && *sid != session_site
                    {
                        return false;
                    }
                    allow_all || allowed_sites.contains(sid)
                })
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

/// API-09-025 申请跨域登录一次性码（B1-R15）：校验当前成员对目标站点的有效准入，
/// 仅返回明文一次性码一次；库内只保存摘要，不跨站共享 Cookie。
pub async fn issue_site_code(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &SiteCodeReq,
) -> AppResult<Value> {
    let principal = ctx.principal;
    if principal.realm != Realm::Customer {
        return Err(ApiError::conflict("09_025_SITE", "目标未授权"));
    }
    let Some(member_id) = principal.member_id else {
        return Err(ApiError::conflict("09_025_SITE", "目标未授权"));
    };
    let Some(customer_id) = principal.customer_id else {
        return Err(ApiError::conflict("09_025_SITE", "目标未授权"));
    };
    let path = input.return_path.trim();
    if path.is_empty()
        || path.len() > 512
        || !path.starts_with('/')
        || path.starts_with("//")
        || path.contains('\r')
        || path.contains('\n')
    {
        return Err(ApiError::invalid_field("return_path", "仅允许本站相对路径"));
    }
    let allowed: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_member_site ms
            JOIN cms_site s ON s.id = ms.site_id
            JOIN iam_member m ON m.id = ms.member_id
            WHERE ms.member_id = $1 AND ms.site_id = $2
              AND m.account_id = $3 AND m.state = 'active'
              AND (m.ends_at IS NULL OR m.ends_at > $4)
              AND ms.starts_at <= $4 AND (ms.ends_at IS NULL OR ms.ends_at > $4)
              AND s.status IN ('active', 'maintenance')
        )
        "#,
    )
    .bind(member_id)
    .bind(input.site_id)
    .bind(principal.account_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !allowed {
        return Err(ApiError::conflict("09_025_SITE", "目标未授权"));
    }
    let code = crate::auth::generate_token();
    let digest = crate::auth::hash_token(&code);
    let expires_at = ctx.now + Duration::minutes(5);
    sqlx::query(
        r#"
        INSERT INTO iam_challenge (account_id, purpose, digest, expires_at, context, created_at, updated_at)
        VALUES ($1, 'site_code', $2, $3, $4, $5, $5)
        "#,
    )
    .bind(principal.account_id)
    .bind(&digest)
    .bind(expires_at)
    .bind(json!({
        "site_id": input.site_id,
        "member_id": member_id,
        "customer_id": customer_id,
        "return_path": path,
    }))
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_customer(customer_id).scoped_site(input.site_id);
    write_audit(
        tx,
        &scoped,
        "portal.site_code",
        "iam_challenge",
        None,
        None,
        Some(json!({
            "site_id": input.site_id,
            "member_id": member_id,
            "return_path": path,
            "expires_at": expires_at,
        })),
    )
    .await?;
    Ok(json!({
        "code": code,
        "expires_at": hope_core::format_beijing(expires_at),
    }))
}

/// 兑换前按摘要定位账号（用于幂等键主体归属），不消费挑战。
pub async fn site_code_account(pool: &PgPool, code: &str) -> AppResult<Option<Uuid>> {
    let digest = crate::auth::hash_token(code.trim());
    sqlx::query_scalar(
        "SELECT account_id FROM iam_challenge WHERE purpose = 'site_code' AND digest = $1 LIMIT 1",
    )
    .bind(digest)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)
}

/// API-09-026 兑换本站客户会话（B1-R15）：一次性核销并签发目标站点独立客户会话。
pub async fn exchange_site_code(
    tx: &mut Transaction<'_, Postgres>,
    config: &hope_core::Config,
    now: DateTime<Utc>,
    trace_key: &str,
    code: &str,
    device: Option<&str>,
) -> AppResult<(Value, String, Uuid)> {
    let digest = crate::auth::hash_token(code.trim());
    let row = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            String,
            DateTime<Utc>,
            Option<DateTime<Utc>>,
            Value,
        ),
    >(
        r#"
        SELECT id, account_id, purpose, expires_at, used_at, context
        FROM iam_challenge
        WHERE purpose = 'site_code' AND digest = $1
        FOR UPDATE
        "#,
    )
    .bind(&digest)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((challenge_id, account_id, _purpose, expires_at, used_at, context)) = row else {
        return Err(ApiError::conflict("09_026_CODE", "无效或已使用"));
    };
    if used_at.is_some() || expires_at <= now {
        return Err(ApiError::conflict("09_026_CODE", "无效或已使用"));
    }
    let site_id: Uuid = context
        .get("site_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| ApiError::conflict("09_026_CODE", "无效或已使用"))?;
    let member_id: Uuid = context
        .get("member_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| ApiError::conflict("09_026_CODE", "无效或已使用"))?;
    let customer_id: Option<Uuid> = context
        .get("customer_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok());
    let acc = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT realm, state, auth_epoch FROM iam_account WHERE id = $1",
    )
    .bind(account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((realm, state, epoch)) = acc else {
        return Err(ApiError::conflict("09_026_CODE", "无效或已使用"));
    };
    if realm != "customer" || state != "active" {
        return Err(ApiError::conflict("09_026_CODE", "无效或已使用"));
    }
    let allowed: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_member_site ms
            JOIN cms_site s ON s.id = ms.site_id
            JOIN iam_member m ON m.id = ms.member_id
            WHERE ms.member_id = $1 AND ms.site_id = $2 AND m.account_id = $3
              AND m.state = 'active' AND (m.ends_at IS NULL OR m.ends_at > $4)
              AND ms.starts_at <= $4 AND (ms.ends_at IS NULL OR ms.ends_at > $4)
              AND s.status IN ('active', 'maintenance')
        )
        "#,
    )
    .bind(member_id)
    .bind(site_id)
    .bind(account_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !allowed {
        return Err(ApiError::conflict("09_026_CODE", "无效或已使用"));
    }
    let token = crate::auth::generate_token();
    let token_hash = crate::auth::hash_token(&token);
    let session_expires = now + Duration::minutes(config.session_ttl_minutes);
    let session_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_session
            (account_id, token_hash, site_id, member_id, device, epoch, mfa_verified,
             last_seen_at, expires_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, true, $7, $8, $7, $7)
        RETURNING id
        "#,
    )
    .bind(account_id)
    .bind(&token_hash)
    .bind(site_id)
    .bind(member_id)
    .bind(device)
    .bind(epoch)
    .bind(now)
    .bind(session_expires)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_challenge SET used_at = $2, attempts = attempts + 1, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(challenge_id)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_event = AuditEvent::allow(
        trace_key,
        account_id.to_string(),
        "auth.site_code_exchange",
        "iam_session",
        Some(session_id),
        Some(json!({
            "before": null,
            "after": {
                "member_id": member_id,
                "site_id": site_id,
                "expires_at": session_expires,
                "challenge_id": challenge_id
            }
        })),
        now,
    )
    .with_account(Some(account_id))
    .with_origin("api")
    .with_scope(Some(site_id), None, customer_id);
    audit::write_tx(tx, &audit_event)
        .await
        .map_err(ApiError::internal)?;
    Ok((
        json!({
            "member_id": member_id,
            "expires_at": hope_core::format_beijing(session_expires),
        }),
        token,
        session_id,
    ))
}

/// API-09-018 选择客户空间：按 member_id 校验本人有效成员关系与站点准入，
/// 轮换会话（旧会话立即失效并签发新会话凭据）并清空旧上下文（B1-R07 / G08）。
/// 返回 `(响应数据, 新会话令牌)`：响应数据仅含 `customer_id`/`site_id`（API-09-018），
/// 会话令牌只经安全 Cookie 下发，不进入响应体（B1-R11）。
pub async fn switch_context(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &ContextSwitch,
) -> AppResult<(Value, String, Uuid)> {
    let principal = ctx.principal;
    if principal.realm != Realm::Customer {
        return Err(ApiError::conflict("09_018_CONTEXT_DENIED", "空间未授权"));
    }
    let current = sqlx::query_as::<
        _,
        (
            Option<Uuid>,
            Option<Uuid>,
            Option<String>,
            DateTime<Utc>,
            i64,
            bool,
        ),
    >(
        "SELECT site_id, member_id, device, expires_at, epoch, mfa_verified FROM iam_session WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
    )
    .bind(principal.session_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((old_site, old_member, device, expires_at, epoch, mfa_verified)) = current else {
        return Err(ApiError::state_conflict(
            "09_018_CONTEXT_DENIED",
            "会话不可用",
        ));
    };
    let member: Option<(Uuid, Uuid)> = sqlx::query_as(
        r#"
        SELECT id, customer_id FROM iam_member
        WHERE id = $1 AND account_id = $2 AND state = 'active'
          AND (ends_at IS NULL OR ends_at > $3)
        FOR UPDATE
        "#,
    )
    .bind(input.member_id)
    .bind(principal.account_id)
    .bind(ctx.now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((member_id, customer_id)) = member else {
        return Err(ApiError::conflict("09_018_CONTEXT_DENIED", "空间未授权"));
    };
    let site_id: Option<Uuid> = match principal.site_id {
        Some(site) => Some(site),
        None => sqlx::query_scalar(
            r#"
            SELECT ms.site_id FROM iam_member_site ms JOIN cms_site s ON s.id = ms.site_id
            WHERE ms.member_id = $1 AND ms.starts_at <= $2
              AND (ms.ends_at IS NULL OR ms.ends_at > $2)
              AND s.status NOT IN ('disabled', 'recycled')
            ORDER BY ms.starts_at DESC LIMIT 1
            "#,
        )
        .bind(member_id)
        .bind(ctx.now)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?,
    };
    let Some(site_id) = site_id else {
        return Err(ApiError::conflict("09_018_CONTEXT_DENIED", "空间未授权"));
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
    .bind(site_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !site_ok {
        return Err(ApiError::conflict("09_018_CONTEXT_DENIED", "空间未授权"));
    }
    // 轮换会话：撤销旧会话，签发新令牌绑定新站点/成员（旧令牌立即失效，旧视图上下文清空）。
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(principal.session_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let token = crate::auth::generate_token();
    let token_hash = crate::auth::hash_token(&token);
    let new_session_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_session
            (account_id, token_hash, site_id, member_id, device, epoch, mfa_verified,
             last_seen_at, expires_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $8, $8)
        RETURNING id
        "#,
    )
    .bind(principal.account_id)
    .bind(&token_hash)
    .bind(site_id)
    .bind(member_id)
    .bind(device)
    .bind(epoch)
    .bind(mfa_verified)
    .bind(ctx.now)
    .bind(expires_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_customer(customer_id).scoped_site(site_id);
    write_audit(
        tx,
        &scoped,
        "portal.context_switch",
        "iam_member",
        Some(member_id),
        Some(json!({
            "site_id": old_site,
            "member_id": old_member,
            "session_id": principal.session_id
        })),
        Some(json!({
            "site_id": site_id,
            "customer_id": customer_id,
            "member_id": member_id,
            "session_id": new_session_id
        })),
    )
    .await?;
    // API-09-018 返回 customer_id/site_id 与会话新版本（B1-R15）；会话令牌只经 Cookie 下发（B1-R11）。
    Ok((
        json!({
            "customer_id": customer_id,
            "site_id": site_id,
            "row_version": 1
        }),
        token,
        new_session_id,
    ))
}

/// G28/API-09-088：当前客户本人维护 extra.display_name / extra.avatar_id，不改实名与登录凭据。
pub async fn update_me_profile(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    if_match: Option<&str>,
    input: &MeProfile,
) -> AppResult<Value> {
    let principal = ctx.principal;
    if principal.realm != Realm::Customer {
        return Err(ApiError::forbidden("仅当前客户本人可维护展示资料"));
    }
    let member_id = principal
        .member_id
        .ok_or_else(|| ApiError::forbidden("缺少客户成员身份"))?;
    if input.display_name.is_none() && input.avatar_id.is_none() {
        return Err(ApiError::invalid_field("display_name", "至少提交一项"));
    }
    let row = sqlx::query_as::<_, (Option<String>, Option<Uuid>, i64, Uuid, Uuid)>(
        "SELECT display_name, avatar_id, row_version, customer_id, account_id FROM iam_member WHERE id = $1 FOR UPDATE",
    )
    .bind(member_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    let new_display = match &input.display_name {
        Some(name) => {
            let trimmed = name.trim();
            require_len("display_name", trimmed, 1, 80)?;
            Some(trimmed.to_string())
        }
        None => row.0.clone(),
    };
    let new_avatar = match input.avatar_id {
        Some(Some(file_id)) => {
            let file = sqlx::query_as::<_, (String, Option<Uuid>)>(
                "SELECT status, owner_id FROM sys_file WHERE id = $1",
            )
            .bind(file_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let Some((status, owner)) = file else {
                return Err(ApiError::state_conflict("09_088_AVATAR", "无权使用该图片"));
            };
            if status != "ready" || owner != Some(principal.account_id) {
                return Err(ApiError::state_conflict("09_088_AVATAR", "无权使用该图片"));
            }
            Some(file_id)
        }
        Some(None) => None,
        None => row.1,
    };
    let new_version = row.2 + 1;
    sqlx::query(
        "UPDATE iam_member SET display_name = $2, avatar_id = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(member_id)
    .bind(&new_display)
    .bind(new_avatar)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_customer(row.3);
    write_audit(
        tx,
        &scoped,
        "portal.me_profile",
        "iam_member",
        Some(member_id),
        Some(json!({"display_name": row.0, "avatar_id": row.1})),
        Some(json!({"display_name": new_display, "avatar_id": new_avatar})),
    )
    .await?;
    let login: String = sqlx::query_scalar("SELECT login FROM iam_account WHERE id = $1")
        .bind(row.4)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(json!({
        "display_name": new_display.unwrap_or(login),
        "avatar_id": new_avatar,
        "row_version": new_version
    }))
}

// ---------------------------------------------------------------------------
// 审批复核与可授范围校验（B1-QA-05）
// ---------------------------------------------------------------------------

/// 填充员工目标的部门/主体/任职范围（B1-R12）。
async fn fill_employee_target(
    tx: &mut Transaction<'_, Postgres>,
    target: &mut TargetObject,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let dept: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT dept_id FROM org_assignment
        WHERE employee_id = $1 AND primary_job
          AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(employee_id)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    target.owner_employee_id = Some(employee_id);
    target.dept_id = dept;
    if let Some(d) = dept {
        target.dept_ancestors = dept_ancestors_in(tx, d).await?;
        target.entity_id =
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT entity_id FROM org_dept WHERE id = $1")
                .bind(d)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?
                .flatten();
    }
    Ok(())
}

/// 构造部门目标对象（含祖先链与主体），供审批目标与复核范围校验复用（B1-R12）。
pub async fn dept_target(
    tx: &mut Transaction<'_, Postgres>,
    dept_id: Uuid,
) -> AppResult<TargetObject> {
    let entity_id: Option<Uuid> =
        sqlx::query_scalar("SELECT entity_id FROM org_dept WHERE id = $1")
            .bind(dept_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten();
    let ancestors = dept_ancestors_in(tx, dept_id).await?;
    Ok(TargetObject {
        resource: "org_dept",
        id: dept_id,
        dept_id: Some(dept_id),
        dept_ancestors: ancestors,
        entity_id,
        ..Default::default()
    })
}

/// 按审批资源与对象编号推导目标对象的范围属性（B1-R12）。
async fn approval_target(
    tx: &mut Transaction<'_, Postgres>,
    resource: &str,
    object_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<TargetObject> {
    let mut t = TargetObject::default();
    match resource {
        "iam_binding" => {
            // 目标账号：员工任职 → 部门/主体
            t.owner_account_id = Some(object_id);
            if let Some(emp) = employee_of_account_in(tx, object_id).await? {
                fill_employee_target(tx, &mut t, emp, now).await?;
            }
        }
        "iam_rule" => {
            // 主体可能是角色（全局）、账号或客户成员
            let is_role: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_role WHERE id = $1)")
                    .bind(object_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if !is_role {
                if let Some(emp) = employee_of_account_in(tx, object_id).await? {
                    t.owner_account_id = Some(object_id);
                    fill_employee_target(tx, &mut t, emp, now).await?;
                } else {
                    t.customer_id =
                        sqlx::query_scalar("SELECT customer_id FROM iam_member WHERE id = $1")
                            .bind(object_id)
                            .fetch_optional(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                }
            }
        }
        _ => {}
    }
    Ok(t)
}

/// 复核人是否具备复核该目标事项的资格与数据范围（B1-R12）：
/// 账号为启用员工域、员工在职/休假、绑定与任职在有效期内（复用 `load_rules_in`），
/// 且有效规则在目标对象的主体/站点/客户/部门范围内允许对应资源与动作（显式禁止优先）。
pub async fn reviewer_can_review(
    tx: &mut Transaction<'_, Postgres>,
    reviewer_account_id: Uuid,
    resource: &str,
    target: &TargetObject,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let acc: Option<(String, String, Option<Uuid>)> =
        sqlx::query_as("SELECT realm, state, employee_id FROM iam_account WHERE id = $1")
            .bind(reviewer_account_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((realm, state, employee_id)) = acc else {
        return Ok(false);
    };
    if realm != "staff" || state != "active" {
        return Ok(false);
    }
    let Some(emp_id) = employee_id else {
        return Ok(false);
    };
    let emp_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
            .bind(emp_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !matches!(emp_state.as_deref(), Some("active") | Some("leave")) {
        return Ok(false);
    }
    let reviewer = match principal_for_account_in(tx, reviewer_account_id, None, now).await {
        Ok(p) => p,
        Err(_) => return Ok(false),
    };
    let rules = load_rules_in(tx, reviewer_account_id, None, now).await?;
    for action in [
        "binding",
        "create",
        "update",
        "config_roles",
        "sm1505-1-a01",
    ] {
        if hope_core::evaluate(&reviewer, &rules, target, resource, action, now).allowed {
            return Ok(true);
        }
    }
    // B3 S2 项目交付：项目类资源以该资源的只读范围（list/read）作为复核资格兜底
    if resource.starts_with("pm_") {
        for action in ["read", "list"] {
            if hope_core::evaluate(&reviewer, &rules, target, resource, action, now).allowed {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// 审批消费绑定：审批单必须与目标对象、业务动作、送审原单版本一致（§10.3/§10.6，B1-R03）。
#[derive(Debug, Clone)]
pub struct ApprovalBinding<'a> {
    pub resource: &'a str,
    pub object_id: Uuid,
    pub action: &'a str,
    pub source_version: i64,
    /// 目标对象范围属性；为空时按 resource/object_id 推导（B1-R12）。
    pub target: Option<TargetObject>,
}

/// 只读校验复核审批单（不写 consumed_at）：真实存在、已通过、绑定目标对象/动作/原版本、
/// 提交人为本人、复核人非提交人且为有权在职员工，并按 `ApprovalBindingSpec` 白名单逐字段比对快照。
pub async fn validate_approval_readonly(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    approval_id: Option<Uuid>,
    binding: &ApprovalBinding<'_>,
    invalid_code: &str,
    now: DateTime<Utc>,
) -> AppResult<Uuid> {
    let Some(approval_id) = approval_id else {
        return Err(ApiError::state_conflict(invalid_code, "缺少复核审批单"));
    };
    // B5 S0：白名单校验（禁止只比四元组，不在白名单的 resource/action 一律拒绝）
    let spec = crate::binding::spec_for(binding.resource, binding.action)
        .ok_or_else(|| ApiError::state_conflict(invalid_code, "审批绑定不在服务端白名单内"))?;
    let row = sqlx::query_as::<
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
            serde_json::Value,
        ),
    >(
        "SELECT resource, object_id, action, source_version, state, applicant_id, decided_by, consumed_at, form_snapshot FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(approval_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::state_conflict(invalid_code, "复核审批单不存在"))?;
    let (
        res,
        object_id,
        action,
        source_version,
        state,
        applicant,
        decided_by,
        consumed_at,
        snapshot,
    ) = row;
    if res != binding.resource || state != "approved" {
        return Err(ApiError::state_conflict(
            invalid_code,
            "复核审批单未通过或类型不符",
        ));
    }
    if object_id != binding.object_id
        || !(action == binding.action || action == spec.binding_action)
    {
        return Err(ApiError::state_conflict(
            invalid_code,
            "审批单与目标对象或动作不符",
        ));
    }
    if source_version != binding.source_version {
        return Err(ApiError::state_conflict(
            invalid_code,
            "审批期间原单已变更，需重新送审",
        ));
    }
    if consumed_at.is_some() {
        return Err(ApiError::state_conflict(
            invalid_code,
            "审批单已使用，不可重复使用",
        ));
    }
    if applicant != principal.account_id {
        return Err(ApiError::state_conflict(
            invalid_code,
            "审批单提交人与当前操作人不符",
        ));
    }
    let Some(decided_by) = decided_by else {
        return Err(ApiError::state_conflict(
            invalid_code,
            "复核审批单缺少复核人",
        ));
    };
    if decided_by == applicant || decided_by == principal.account_id {
        return Err(ApiError::state_conflict(invalid_code, "复核人不得为提交人"));
    }
    // B1-R12：复核人须为在职员工、绑定/任职有效，且有效规则范围覆盖审批目标
    let target = match &binding.target {
        Some(t) => t.clone(),
        None => approval_target(tx, binding.resource, binding.object_id, now).await?,
    };
    if !reviewer_can_review(tx, decided_by, binding.resource, &target, now).await? {
        return Err(ApiError::state_conflict(
            invalid_code,
            "复核人无权复核该事项",
        ));
    }
    // B5 S0：逐字段快照比对（金额按 BigDecimal 规范化），防止批 100 执行 99999
    if !spec.required_snapshot_fields.is_empty() {
        let Some(current) =
            crate::binding::snapshot_for(tx, spec.binding_resource, binding.object_id).await?
        else {
            return Err(ApiError::state_conflict(
                invalid_code,
                "审批绑定业务对象不存在或无法核对快照",
            ));
        };
        crate::binding::compare_snapshot_fields(&snapshot, &current, spec.required_snapshot_fields)
            .map_err(|msg| ApiError::state_conflict(invalid_code, msg))?;
    }
    Ok(approval_id)
}

/// 只读校验 + 统一一次性消费（消费写入仅由 `hope_iam::binding::mark_consumed` 执行）。
pub async fn consume_approval(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    approval_id: Option<Uuid>,
    binding: &ApprovalBinding<'_>,
    invalid_code: &str,
    now: DateTime<Utc>,
) -> AppResult<Uuid> {
    let id =
        validate_approval_readonly(tx, principal, approval_id, binding, invalid_code, now).await?;
    crate::binding::mark_consumed(tx, id, principal.account_id, now, invalid_code).await?;
    Ok(id)
}

/// 兼容既有调用点：先只读校验（含白名单+快照比对）再一次性消费；消费写入集中在 binding 模块。
pub async fn validate_approval(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    approval_id: Option<Uuid>,
    binding: &ApprovalBinding<'_>,
    invalid_code: &str,
    now: DateTime<Utc>,
) -> AppResult<Uuid> {
    consume_approval(tx, principal, approval_id, binding, invalid_code, now).await
}

/// 模块 10 审核执行器复用：只校验不消费（由执行器同事务调用 consume_approval 完成消费）。
pub async fn validate_approval_for_review(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    approval_id: Uuid,
    binding: &ApprovalBinding<'_>,
    invalid_code: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    validate_approval_readonly(tx, principal, Some(approval_id), binding, invalid_code, now)
        .await
        .map(|_| ())
}

fn spec_covers(caller: &hope_core::ScopeSpec, target: &hope_core::ScopeSpec) -> bool {
    // target 为空集合表示“全部范围”，调用人必须同样为空（全量）才能覆盖。
    let covers = |c: &Vec<Uuid>, t: &Vec<Uuid>| {
        if t.is_empty() {
            c.is_empty()
        } else {
            c.is_empty() || t.iter().all(|x| c.contains(x))
        }
    };
    covers(&caller.entity_ids, &target.entity_ids)
        && covers(&caller.dept_ids, &target.dept_ids)
        && covers(&caller.employee_ids, &target.employee_ids)
        && covers(&caller.site_ids, &target.site_ids)
        && covers(&caller.customer_ids, &target.customer_ids)
}

fn fields_cover(caller: &FieldModes, target: &FieldModes) -> bool {
    target.fields.iter().enumerate().all(|(idx, field)| {
        let mode = target
            .modes
            .get(idx)
            .map(|s| s.as_str())
            .unwrap_or("masked");
        if mode == "full" {
            hope_core::field_mode(caller, field) == Some("full")
        } else {
            true
        }
    })
}

/// 调用人是否可将目标角色授予他人：目标角色规则范围与字段须被调用人自身授权覆盖。
pub async fn caller_can_grant_role(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    role_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules = load_rules_in(tx, principal.account_id, principal.member_id, now).await?;
    // B1-R04：取消 full_admin 短路，目标角色规则须逐项被调用人自身有效规则覆盖。
    let scope: Option<Value> = sqlx::query_scalar("SELECT scope FROM iam_role WHERE id = $1")
        .bind(role_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let Some(scope) = scope else {
        return Ok(false);
    };
    let role_scope: crate::models::RoleScope = serde_json::from_value(scope).unwrap_or_default();
    let mut entity_all = false;
    let mut entity_ids: Vec<Uuid> = Vec::new();
    let mut dept_ids: Vec<Uuid> = Vec::new();
    for r in rules.iter().filter(|r| r.effect == Effect::Allow) {
        if r.scope_kind == ScopeKind::AllAuthorized {
            if r.scope_spec.entity_ids.is_empty() {
                entity_all = true;
            } else {
                entity_ids.extend(r.scope_spec.entity_ids.iter().copied());
            }
            dept_ids.extend(r.scope_spec.dept_ids.iter().copied());
        }
    }
    if !entity_all && !role_scope.entity_ids.iter().all(|e| entity_ids.contains(e)) {
        return Ok(false);
    }
    if !role_scope.dept_ids.is_empty()
        && !role_scope
            .dept_ids
            .iter()
            .all(|d| dept_ids.contains(d) || Some(*d) == principal.primary_dept_id)
    {
        return Ok(false);
    }
    let target_rules = sqlx::query_as::<_, (String, String, Value, Value)>(
        r#"
        SELECT resource, action, scope_spec, field_modes FROM iam_rule
        WHERE role_id = $1 AND effect = 'allow' AND starts_at <= $2
          AND (ends_at IS NULL OR ends_at > $2)
        "#,
    )
    .bind(role_id)
    .bind(now)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (res, act, spec, fm) in target_rules {
        let target_spec: hope_core::ScopeSpec = serde_json::from_value(spec).unwrap_or_default();
        let target_fields: FieldModes = serde_json::from_value(fm).unwrap_or_default();
        let covered = rules.iter().any(|r| {
            r.effect == Effect::Allow
                && r.starts_at <= now
                && r.ends_at.is_none_or(|e| e > now)
                && (r.resource == "*" || r.resource == res)
                && (r.action == "*" || r.action == act)
                && r.scope_kind == ScopeKind::AllAuthorized
                && spec_covers(&r.scope_spec, &target_spec)
                && fields_cover(&r.field_modes, &target_fields)
        });
        if !covered {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 部门管理范围校验：调用人可维护该部门（全量授权、主岗部门、或规则指定部门/其祖先）。
pub async fn caller_can_manage_dept(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    dept_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules = load_rules_in(tx, principal.account_id, principal.member_id, now).await?;
    let full_admin = rules.iter().any(|r| {
        r.effect == Effect::Allow
            && r.resource == "org_position"
            && (r.action == "*" || r.action == "config_roles")
            && r.scope_kind == ScopeKind::AllAuthorized
            && r.scope_spec.dept_ids.is_empty()
            && r.scope_spec.entity_ids.is_empty()
    });
    if full_admin {
        return Ok(true);
    }
    if principal.primary_dept_id == Some(dept_id) {
        return Ok(true);
    }
    let ancestors: Vec<Uuid> = sqlx::query_scalar(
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
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(rules.iter().any(|r| {
        r.effect == Effect::Allow
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
            && (r.resource == "*" || r.resource == "org_position")
            && (r.action == "*" || r.action == "config_roles")
            && (r.scope_spec.dept_ids.contains(&dept_id)
                || r.scope_spec.dept_ids.iter().any(|d| ancestors.contains(d)))
    }))
}

/// 校验授权规则请求范围/字段不超出调用人自身权限（09_021_RULE_SCOPE / 09_021_FIELD_EXCESS）。
#[allow(clippy::too_many_arguments)]
pub async fn check_rule_grant(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    resource: &str,
    action: &str,
    effect: &str,
    scope_kind: ScopeKind,
    scope_spec: &hope_core::ScopeSpec,
    field_modes: &FieldModes,
    now: DateTime<Utc>,
) -> AppResult<()> {
    // B1-R04：不再对 full_admin 无条件放行；allow 与 deny 规则都必须落在调用人自身有效规则边界内，
    // 因此无法通过 create_rule 重建 iam_member、sys_audit 等已被收敛的越权规则。
    let _ = effect;
    let rules = load_rules_in(tx, principal.account_id, principal.member_id, now).await?;
    let covering: Vec<&hope_core::EffectiveRule> = rules
        .iter()
        .filter(|r| {
            r.effect == Effect::Allow
                && r.starts_at <= now
                && r.ends_at.is_none_or(|e| e > now)
                && (r.resource == "*" || r.resource == resource)
                && (r.action == "*" || r.action == action)
                && r.scope_kind == ScopeKind::AllAuthorized
                && spec_covers(&r.scope_spec, scope_spec)
                && (scope_kind != ScopeKind::AllAuthorized
                    || (r.scope_spec.entity_ids.is_empty()
                        && r.scope_spec.site_ids.is_empty()
                        && r.scope_spec.customer_ids.is_empty()
                        && r.scope_spec.dept_ids.is_empty()
                        && r.scope_spec.employee_ids.is_empty()))
        })
        .collect();
    if covering.is_empty() {
        return Err(ApiError::state_conflict(
            "09_021_RULE_SCOPE",
            "范围不合法或超出可授范围",
        ));
    }
    // 字段明文（full）不作为可授边界直接放行：create_rule 对 full 字段强制独立复核
    // （09_021_FIELD_EXCESS），由复核人确认后方可放开；资源/动作/数据范围仍须严格被调用人覆盖。
    let _ = field_modes;
    Ok(())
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
            // B1-R10：任一有效禁止规则（不限范围类型）均从权限点清单剔除。
            r.effect == Effect::Deny
                && r.starts_at <= now
                && r.ends_at.is_none_or(|e| e > now)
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
            // 兼容桥接：本分支仅改后端与目录三位编号，未改动的 04 前端仍按旧两位编号判定
            // API-04-77～094；同时输出旧编号别名，待前端目录同步后移除（TECH §16.10）。
            if let (Some(alias_id), Some(alias_code)) = (
                point
                    .api_id
                    .strip_prefix("API-04-0")
                    .filter(|rest| rest.len() == 2)
                    .map(|rest| format!("API-04-{rest}")),
                point
                    .code
                    .strip_prefix("api.04.0")
                    .filter(|rest| rest.len() == 2)
                    .map(|rest| format!("api.04.{rest}")),
            ) {
                permissions.push(json!({
                    "api_id": alias_id,
                    "code": alias_code,
                    "resource": point.resource,
                    "action": point.action,
                }));
            }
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
