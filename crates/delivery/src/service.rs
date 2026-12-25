use chrono::{DateTime, Duration, NaiveDate, Utc};
use hope_contract::pm_link::{self, TriggerKind};
use hope_core::{ApiError, AppResult, Realm, TargetObject, find_transition};
use hope_iam::{WriteCtx, check_if_match};
use serde_json::{Value, json};
use sqlx::{FromRow, Postgres, Transaction};
use uuid::Uuid;

use crate::models::{
    ActionReq, CreateAcceptance, CreateChange, CreateDefect, CreateDelivery, CreateDeployment,
    CreateHandover, CreateMember, CreateMilestone, CreateProject, CreateRequirement, CreateRisk,
    CreateTask, CreateTemplate, CreateWorklog, PatchProject, PatchTask, UpdateMember,
};
use crate::state::{
    SM0401_1, SM0404_1, SM0405_1, SM0406_1, SM0407_1, SM0411_1, SM0412_1, SM0413_1, SM0415_1,
};
use crate::{
    is_blocking, money, new_pm_code, parse_decimal, parse_signed_decimal, project_no,
    redacted_value, require_text, severity_allowed, today_beijing,
};

#[derive(Debug, Clone, FromRow)]
pub struct ProjectRow {
    pub id: Uuid,
    pub project_no: String,
    pub name: String,
    pub contract_id: Uuid,
    pub customer_id: Uuid,
    pub manager_id: Uuid,
    pub acceptance_contact_id: Option<Uuid>,
    pub target: String,
    pub plan_start: NaiveDate,
    pub plan_end: NaiveDate,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub budget_hours: Option<BigDecimal>,
    pub status: String,
    pub early_approval_id: Option<Uuid>,
    pub early_limit: Option<Value>,
    pub archived_at: Option<DateTime<Utc>>,
    pub row_version: i64,
    pub entity_id: Option<Uuid>,
}

use bigdecimal::BigDecimal;

const PROJECT_COLS: &str = "p.id, p.project_no, p.name, p.contract_id, p.customer_id, p.manager_id, p.acceptance_contact_id, p.target, p.plan_start, p.plan_end, p.started_at, p.completed_at, p.budget_hours, p.status, p.early_approval_id, p.early_limit, p.archived_at, p.row_version, c.entity_id";

pub(crate) async fn load_project_for_update(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> AppResult<ProjectRow> {
    let sql = format!(
        "SELECT {PROJECT_COLS} FROM pm_project p JOIN ct_contract c ON c.id = p.contract_id WHERE p.id = $1 FOR UPDATE OF p"
    );
    sqlx::query_as::<_, ProjectRow>(&sql)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)
}

pub(crate) async fn load_project_plain(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> AppResult<ProjectRow> {
    let sql = format!(
        "SELECT {PROJECT_COLS} FROM pm_project p JOIN ct_contract c ON c.id = p.contract_id WHERE p.id = $1"
    );
    sqlx::query_as::<_, ProjectRow>(&sql)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)
}

async fn staff_employee(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    if ctx.principal.realm != Realm::Staff {
        return Err(ApiError::forbidden("仅员工可执行该操作"));
    }
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("仅员工可执行该操作"))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn write_audit_redacted(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    entity_id: Option<Uuid>,
    customer_id: Option<Uuid>,
) -> AppResult<Uuid> {
    let mut scoped = ctx.clone();
    if let Some(e) = entity_id {
        scoped = scoped.scoped_entity(e);
    }
    if let Some(c) = customer_id {
        scoped = scoped.scoped_customer(c);
    }
    hope_iam::write_audit(
        tx,
        &scoped,
        action,
        object_type,
        object_id,
        before.map(|v| redacted_value(&v)),
        after.map(|v| redacted_value(&v)),
    )
    .await
}

pub(crate) async fn write_pm_event(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    kind: &str,
    body: &str,
    changes: Option<Value>,
    published: bool,
) -> AppResult<Uuid> {
    sqlx::query_scalar(
        r#"
        INSERT INTO pm_event
            (project_id, actor_id, kind, body, changes, published, happened_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7, $7)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(ctx.principal.account_id)
    .bind(kind)
    .bind(body)
    .bind(changes)
    .bind(published)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn bump_project(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<i64> {
    sqlx::query_scalar(
        "UPDATE pm_project SET updated_at = $2, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(project_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn employee_active(tx: &mut Transaction<'_, Postgres>, employee_id: Uuid) -> AppResult<bool> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
        .bind(employee_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(matches!(state.as_deref(), Some("active") | Some("leave")))
}

async fn project_member_active(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let exists: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM pm_member
            WHERE project_id = $1 AND employee_id = $2
              AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
        )
        "#,
    )
    .bind(project_id)
    .bind(employee_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(exists)
}

/// 交付主管：项目经理的直属/上级管理链，或项目经理所在部门（含祖先部门）的在任负责人；
/// 且在任员工。用于 A07/A08/A09–A13 服务端对象级校验与对象协作范围。
async fn is_project_supervisor(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
    manager_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if employee_id == manager_id {
        return Ok(true);
    }
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !active {
        return Ok(false);
    }
    let in_chain: bool = sqlx::query_scalar(
        r#"
        WITH RECURSIVE up(emp, mgr, depth) AS (
            SELECT e.id, a.manager_id, 1
            FROM org_employee e
            LEFT JOIN org_assignment a ON a.employee_id = e.id AND a.primary_job
              AND a.starts_at <= $2 AND (a.ends_at IS NULL OR a.ends_at > $2)
            WHERE e.id = $1
            UNION ALL
            SELECT u.mgr, a2.manager_id, u.depth + 1
            FROM up u
            JOIN org_assignment a2 ON a2.employee_id = u.mgr AND a2.primary_job
              AND a2.starts_at <= $2 AND (a2.ends_at IS NULL OR a2.ends_at > $2)
            WHERE u.mgr IS NOT NULL AND u.depth < 10
        )
        SELECT EXISTS (SELECT 1 FROM up WHERE mgr = $3 AND depth >= 1)
        "#,
    )
    .bind(manager_id)
    .bind(now)
    .bind(employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if in_chain {
        return Ok(true);
    }
    let is_head: bool = sqlx::query_scalar(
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
        SELECT EXISTS (
            SELECT 1 FROM org_head h JOIN dept_tree t ON t.id = h.dept_id
            WHERE h.employee_id = $3
              AND h.starts_at <= $2 AND (h.ends_at IS NULL OR h.ends_at > $2)
        )
        "#,
    )
    .bind(manager_id)
    .bind(now)
    .bind(employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(is_head)
}

/// 线下复核人资格：在职员工 + 启用后台账号 + 有效角色/账号规则具备项目验收权限。
pub(crate) async fn verifier_eligible(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !active {
        return Ok(false);
    }
    let permitted: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM iam_account a
            JOIN iam_binding b ON b.account_id = a.id
            JOIN iam_rule r ON r.effect = 'allow'
                AND (r.role_id = b.role_id OR r.account_id = a.id)
            WHERE a.realm = 'staff' AND a.employee_id = $1 AND a.state = 'active'
              AND b.revoked_at IS NULL AND b.starts_at <= $2
              AND (b.ends_at IS NULL OR b.ends_at > $2)
              AND r.starts_at <= $2 AND (r.ends_at IS NULL OR r.ends_at > $2)
              AND (
                  r.resource = 'pm_acceptance'
                  OR (r.resource = 'pm_project' AND r.action IN ('acceptance', 'sm0401-1-a05', '*'))
                  OR r.resource = '*'
              )
        )
        "#,
    )
    .bind(employee_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(permitted)
}

/// 主管动作对象级校验（矩阵 SM0401-1）：
/// A05 验收通过限项目经理或项目成员；A07/A08/A09–A13 限项目经理或交付主管。
async fn authorize_project_transition(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project: &ProjectRow,
    edge_code: &str,
) -> AppResult<()> {
    let employee = staff_employee(ctx).await?;
    match edge_code {
        "SM0401-1-A05" => {
            if employee == project.manager_id
                || project_member_active(tx, project.id, employee, ctx.now).await?
            {
                Ok(())
            } else {
                Err(ApiError::forbidden(
                    "仅项目经理或项目实施成员可执行验收通过",
                ))
            }
        }
        "SM0401-1-A07" | "SM0401-1-A08" | "SM0401-1-A09" | "SM0401-1-A10" | "SM0401-1-A11"
        | "SM0401-1-A12" | "SM0401-1-A13" => {
            if employee == project.manager_id
                || is_project_supervisor(tx, employee, project.manager_id, ctx.now).await?
            {
                Ok(())
            } else {
                Err(ApiError::forbidden(
                    "仅项目经理或交付主管可执行暂停/复工/终止动作",
                ))
            }
        }
        _ => Ok(()),
    }
}

async fn approval_target(
    tx: &mut Transaction<'_, Postgres>,
    project: &ProjectRow,
    resource: &'static str,
    object_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<TargetObject> {
    let dept_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        SELECT dept_id FROM org_assignment
        WHERE employee_id = $1 AND primary_job
          AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
        ORDER BY starts_at DESC LIMIT 1
        "#,
    )
    .bind(project.manager_id)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(TargetObject {
        resource,
        id: object_id,
        owner_employee_id: Some(project.manager_id),
        dept_id,
        entity_id: project.entity_id,
        customer_id: Some(project.customer_id),
        ..Default::default()
    })
}

#[allow(clippy::too_many_arguments)]
async fn consume_approval(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    approval_id: Option<Uuid>,
    resource: &str,
    object_id: Uuid,
    action: &str,
    source_version: i64,
    target: &TargetObject,
    invalid_code: &str,
) -> AppResult<Uuid> {
    let binding = hope_iam::service::ApprovalBinding {
        resource,
        object_id,
        action,
        source_version,
        target: Some(target.clone()),
    };
    hope_iam::validate_approval(
        tx,
        ctx.principal,
        approval_id,
        &binding,
        invalid_code,
        ctx.now,
    )
    .await
}

async fn ready_evidence(
    tx: &mut Transaction<'_, Postgres>,
    evidence_ids: &[Uuid],
) -> AppResult<Option<Uuid>> {
    for id in evidence_ids {
        if hope_contract::service::file_ready(tx, *id).await? {
            return Ok(Some(*id));
        }
    }
    Ok(None)
}

async fn blocking_defects_open(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
) -> AppResult<bool> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT severity FROM pm_defect WHERE project_id = $1 AND status IN ('open', 'retest', 'reopened')",
    )
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(rows.iter().any(|s| is_blocking(s)))
}

async fn blocking_risks_open(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
) -> AppResult<bool> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT severity FROM pm_risk WHERE project_id = $1 AND closed_at IS NULL",
    )
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(rows.iter().any(|s| is_blocking(s)))
}

// ---------------------------------------------------------------------------
// 合同节点触发事实（CT-06）：全部项目条件满足才写入，事件键幂等；不建应收。
// ---------------------------------------------------------------------------

pub(crate) enum TriggerMatcher {
    Acceptance,
    Launch,
    MilestoneText(String),
}

enum TriggerCond {
    Acceptance,
    Launch,
    Keyword(String),
}

async fn scoped_projects(
    tx: &mut Transaction<'_, Postgres>,
    contract_id: Uuid,
    version_id: Uuid,
) -> AppResult<Vec<Uuid>> {
    sqlx::query_scalar(
        r#"
        SELECT DISTINCT p.id
        FROM pm_scope s
        JOIN ct_line sl ON sl.id = s.line_id
        JOIN ct_line al ON al.version_id = $2 AND al.stable_key = sl.stable_key
        JOIN pm_project p ON p.id = s.project_id
        WHERE p.contract_id = $1 AND s.released_at IS NULL
          AND p.status <> 'ended'
        ORDER BY p.id
        "#,
    )
    .bind(contract_id)
    .bind(version_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)
}

async fn all_projects_ready(
    tx: &mut Transaction<'_, Postgres>,
    project_ids: &[Uuid],
    cond: &TriggerCond,
) -> AppResult<bool> {
    if project_ids.is_empty() {
        return Ok(false);
    }
    for pid in project_ids {
        let ok: bool = match cond {
            TriggerCond::Acceptance => sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pm_acceptance WHERE project_id = $1 AND conclusion = 'passed')",
            )
            .bind(pid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
            TriggerCond::Launch => sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pm_deployment WHERE project_id = $1 AND result = 'success')",
            )
            .bind(pid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
            TriggerCond::Keyword(kw) => {
                let pattern = format!("%{}%", kw.replace('%', "\\%").replace('_', "\\_"));
                sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM pm_milestone WHERE project_id = $1 AND result = 'reached' AND (title ILIKE $2 OR code ILIKE $2))",
                )
                .bind(pid)
                .bind(pattern)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?
            }
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

fn term_cond(matcher: &TriggerMatcher, trigger: &str, milestone_text: &str) -> Option<TriggerCond> {
    let kind = pm_link::classify_trigger(trigger);
    match (matcher, kind) {
        (TriggerMatcher::Acceptance, TriggerKind::Acceptance) => Some(TriggerCond::Acceptance),
        (TriggerMatcher::Launch, TriggerKind::Launch) => Some(TriggerCond::Launch),
        (TriggerMatcher::MilestoneText(text), TriggerKind::Milestone(kw)) => {
            let haystack = format!(
                "{} {}",
                text.to_ascii_lowercase(),
                milestone_text.to_ascii_lowercase()
            );
            if kw.is_empty() || !haystack.contains(&kw.to_ascii_lowercase()) {
                None
            } else {
                Some(TriggerCond::Keyword(kw))
            }
        }
        _ => None,
    }
}

/// 节点达成时核查约定收款节点：全部项目条件满足才写触发事实与幂等通知（CT-06）。
pub(crate) async fn evaluate_contract_triggers(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract_id: Uuid,
    matcher: TriggerMatcher,
    source: &str,
    extra: &Value,
) -> AppResult<Vec<i64>> {
    let Some((version_id, terms_json, _rule)) =
        pm_link::active_version_terms(tx, contract_id).await?
    else {
        return Ok(Vec::new());
    };
    let project_ids = scoped_projects(tx, contract_id, version_id).await?;
    if project_ids.is_empty() {
        return Ok(Vec::new());
    }
    let terms = pm_link::parse_payment_terms(&terms_json, ctx.now);
    let milestone_text = extra
        .get("milestone_text")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut triggered = Vec::new();
    for term in &terms {
        let Some(cond) = term_cond(&matcher, &term.trigger, milestone_text) else {
            continue;
        };
        if !all_projects_ready(tx, &project_ids, &cond).await? {
            continue;
        }
        let mut detail = extra.clone();
        if let Some(map) = detail.as_object_mut() {
            map.insert(
                "project_ids".into(),
                json!(project_ids.iter().map(Uuid::to_string).collect::<Vec<_>>()),
            );
            map.insert("all_projects_ready".into(), json!(true));
        }
        if pm_link::write_installment_trigger(
            tx,
            ctx,
            contract_id,
            version_id,
            term,
            source,
            &detail,
        )
        .await?
        {
            triggered.push(term.installment);
        }
    }
    Ok(triggered)
}

/// 节点撤销/回退时：对已触发分期写入调整事实与通知（不删除原触发事实，不直接改应收）。
pub(crate) async fn adjust_contract_triggers(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract_id: Uuid,
    matcher: TriggerMatcher,
    reason_key: &str,
    extra: &Value,
) -> AppResult<Vec<i64>> {
    let Some((version_id, terms_json, _rule)) =
        pm_link::active_version_terms(tx, contract_id).await?
    else {
        return Ok(Vec::new());
    };
    let terms = pm_link::parse_payment_terms(&terms_json, ctx.now);
    let milestone_text = extra
        .get("milestone_text")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut adjusted = Vec::new();
    for term in &terms {
        if term_cond(&matcher, &term.trigger, milestone_text).is_none() {
            continue;
        }
        if !pm_link::installment_triggered(tx, contract_id, version_id, term.installment).await? {
            continue;
        }
        if pm_link::write_installment_adjust(
            tx,
            ctx,
            contract_id,
            version_id,
            term.installment,
            reason_key,
            extra,
        )
        .await?
        {
            adjusted.push(term.installment);
        }
    }
    Ok(adjusted)
}

async fn write_node_fact_for_contract(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    contract_id: Uuid,
    event_key: &str,
    node_kind: &str,
    facts: Value,
) -> AppResult<()> {
    if let Some((version_id, _, _)) = pm_link::active_version_terms(tx, contract_id).await? {
        pm_link::write_node_fact(tx, ctx, version_id, event_key, node_kind, facts).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// API-04-001 按合同立项
// ---------------------------------------------------------------------------

pub async fn create_project(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateProject,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    require_text("name", &input.name, 1, 180)?;
    require_text("target", &input.target, 1, 1000)?;
    if input.plan_end < input.plan_start {
        return Err(ApiError::invalid_field(
            "plan_end",
            "计划结束不得早于计划开始",
        ));
    }
    if input.scopes.is_empty() {
        return Err(ApiError::invalid_field("scopes", "至少分配一个合同标的"));
    }
    if !employee_active(tx, input.manager_id).await? {
        return Err(ApiError::invalid_field(
            "manager_id",
            "项目经理不存在或已离职",
        ));
    }
    let contract = sqlx::query_as::<_, (String, Option<Uuid>, Uuid, String, Uuid, Uuid)>(
        "SELECT contract_no, entity_id, owner_id, legal_state, customer_id, dept_id FROM ct_contract WHERE id = $1 FOR UPDATE",
    )
    .bind(input.contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let (contract_no, entity_id, contract_owner, legal_state, customer_id, _dept_id) = contract;
    let entity = entity_id.ok_or_else(|| ApiError::guard("04_001_START", "合同缺少签约主体"))?;
    let entity_code: Option<String> =
        sqlx::query_scalar("SELECT code FROM sys_entity WHERE id = $1")
            .bind(entity)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let early_approval_id = match input.early_approval_id {
        Some(id) => {
            let target = TargetObject {
                resource: "ct_contract",
                id: input.contract_id,
                owner_employee_id: Some(contract_owner),
                entity_id: Some(entity),
                customer_id: Some(customer_id),
                ..Default::default()
            };
            let approved = sqlx::query_as::<_, (String, String, Uuid, i64, Option<DateTime<Utc>>)>(
                "SELECT state, resource, object_id, source_version, consumed_at FROM wf_instance WHERE id = $1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let Some((state, resource, object_id, source_version, consumed_at)) = approved else {
                return Err(ApiError::state_conflict(
                    "04_001_START",
                    "提前开工批准不存在",
                ));
            };
            if state != "approved" || resource != "ct_contract" || object_id != input.contract_id {
                return Err(ApiError::state_conflict(
                    "04_001_START",
                    "提前开工批准无效或与合同不符",
                ));
            }
            if consumed_at.is_some() {
                return Err(ApiError::state_conflict(
                    "04_001_START",
                    "提前开工批准已使用",
                ));
            }
            // 复用统一审批消费校验（复核人非申请人且具范围资格；绑定动作 sm0302-3-a01）
            let _ = source_version;
            hope_iam::validate_approval(
                tx,
                ctx.principal,
                Some(id),
                &hope_iam::service::ApprovalBinding {
                    resource: "ct_contract",
                    object_id: input.contract_id,
                    action: "sm0302-3-a01",
                    source_version,
                    target: Some(target),
                },
                "04_001_START",
                ctx.now,
            )
            .await?;
            Some(id)
        }
        None => None,
    };
    if legal_state != "active" && early_approval_id.is_none() {
        return Err(ApiError::guard(
            "04_001_START",
            "合同未生效，须提供经批准的提前开工批准方可提前立项",
        ));
    }
    // 取生效版本（未生效的提前立项取最新锁定版本）
    let version_id: Option<Uuid> = if legal_state == "active" {
        sqlx::query_scalar(
            "SELECT id FROM ct_version WHERE contract_id = $1 AND state = 'active' LIMIT 1",
        )
        .bind(input.contract_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        sqlx::query_scalar(
            "SELECT id FROM ct_version WHERE contract_id = $1 AND state = 'locked' ORDER BY revision DESC LIMIT 1",
        )
        .bind(input.contract_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    };
    let Some(version_id) = version_id else {
        return Err(ApiError::guard("04_001_START", "合同无可用于立项的版本"));
    };
    let early_limit: Option<Value> = match early_approval_id {
        Some(id) => sqlx::query_scalar("SELECT form_snapshot FROM wf_instance WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
        None => None,
    };
    // 校验分配范围与累计分配数量（同一标的分阶段实施须明确数量，禁止超分）
    let mut seen_lines = Vec::new();
    let mut parsed_scopes: Vec<(Uuid, BigDecimal, String)> = Vec::new();
    for sc in &input.scopes {
        if seen_lines.contains(&sc.line_id) {
            return Err(ApiError::guard("04_001_SCOPE_BALANCE", "同一标的重复分配"));
        }
        seen_lines.push(sc.line_id);
        let qty = parse_decimal("quantity", &sc.quantity, 14)?;
        if qty <= 0 {
            return Err(ApiError::invalid_field("quantity", "分配数量须大于 0"));
        }
        require_text("scope", &sc.scope, 1, 2000)?;
        let line_qty: Option<BigDecimal> =
            sqlx::query_scalar("SELECT qty FROM ct_line WHERE id = $1 AND version_id = $2")
                .bind(sc.line_id)
                .bind(version_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        let Some(line_qty) = line_qty else {
            return Err(ApiError::invalid_field("line_id", "标的须属于合同对应版本"));
        };
        let stable_key: Option<Uuid> =
            sqlx::query_scalar("SELECT stable_key FROM ct_line WHERE id = $1 AND version_id = $2")
                .bind(sc.line_id)
                .bind(version_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        let Some(stable_key) = stable_key else {
            return Err(ApiError::invalid_field("line_id", "标的须属于合同对应版本"));
        };
        let allocated: BigDecimal = sqlx::query_scalar(
            r#"
            SELECT COALESCE(SUM(s.quantity), 0)::numeric(20,6)
            FROM pm_scope s
            JOIN ct_line sl ON sl.id = s.line_id
            JOIN pm_project p ON p.id = s.project_id
            WHERE sl.stable_key = $1 AND p.contract_id = $2 AND s.released_at IS NULL
            "#,
        )
        .bind(stable_key)
        .bind(input.contract_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if allocated.clone() + qty.clone() > line_qty {
            return Err(ApiError::guard(
                "04_001_SCOPE_BALANCE",
                "累计有效分配超过合同标的数量",
            ));
        }
        parsed_scopes.push((sc.line_id, qty, sc.scope.trim().to_string()));
    }
    // 合同生效后按交付明细生成待立项事项（ct_delivery_job）；项目类标的须有项目类履约待办
    let mut claimed_jobs: Vec<Uuid> = Vec::new();
    if legal_state == "active" {
        for (line_id, _, _) in &parsed_scopes {
            match pm_link::project_job_for_line(tx, version_id, *line_id).await? {
                Some((job_id, _state)) => claimed_jobs.push(job_id),
                None => {
                    if pm_link::line_has_any_job(tx, version_id, *line_id).await? {
                        return Err(ApiError::guard(
                            "04_001_START",
                            "该标的为免立项授权或服务，不可按项目立项",
                        ));
                    }
                    return Err(ApiError::guard(
                        "04_001_START",
                        "缺少合同生效生成的待立项履约事项",
                    ));
                }
            }
        }
    }
    let pno = project_no(entity_code.as_deref().unwrap_or("E"), ctx.now);
    let project_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_project
            (project_no, name, contract_id, customer_id, manager_id, target, plan_start, plan_end,
             status, early_approval_id, early_limit, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'draft', $9, $10, $11, $11)
        RETURNING id
        "#,
    )
    .bind(&pno)
    .bind(input.name.trim())
    .bind(input.contract_id)
    .bind(customer_id)
    .bind(input.manager_id)
    .bind(input.target.trim())
    .bind(input.plan_start)
    .bind(input.plan_end)
    .bind(early_approval_id)
    .bind(&early_limit)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (line_id, qty, scope) in &parsed_scopes {
        sqlx::query(
            "INSERT INTO pm_scope (project_id, line_id, quantity, scope, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $5)",
        )
        .bind(project_id)
        .bind(line_id)
        .bind(qty)
        .bind(scope)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    // 一名在任项目经理成员记录与项目动态
    sqlx::query(
        "INSERT INTO pm_member (project_id, employee_id, role, rights, starts_at, created_at, updated_at) VALUES ($1, $2, 'manager', $3, $4, $4, $4)",
    )
    .bind(project_id)
    .bind(input.manager_id)
    .bind(json!({"scopes": ["all"], "source": "initiation"}))
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for job_id in &claimed_jobs {
        pm_link::claim_project_job(tx, *job_id, input.manager_id, ctx.now).await?;
    }
    write_pm_event(
        tx,
        ctx,
        project_id,
        "initiated",
        &format!("按合同 {contract_no} 立项：{}", input.name.trim()),
        Some(json!({
            "contract_id": input.contract_id,
            "version_id": version_id,
            "line_ids": parsed_scopes.iter().map(|(l, _, _)| l.to_string()).collect::<Vec<_>>(),
            "delivery_job_ids": claimed_jobs.iter().map(Uuid::to_string).collect::<Vec<_>>(),
            "early_approval_id": early_approval_id,
            "early_limit": early_limit
        })),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.create",
        "pm_project",
        Some(project_id),
        None,
        Some(json!({
            "project_no": pno,
            "contract_id": input.contract_id,
            "manager_id": input.manager_id,
            "status": "draft",
            "scopes": parsed_scopes.iter().map(|(l, q, _)| json!({"line_id": l, "quantity": q.to_string()})).collect::<Vec<_>>(),
            "early_approval_id": early_approval_id
        })),
        Some(entity),
        Some(customer_id),
    )
    .await?;
    Ok(json!({"project_id": project_id, "project_no": pno}))
}

// ---------------------------------------------------------------------------
// API-04-002 设定里程碑
// ---------------------------------------------------------------------------

pub async fn create_milestone(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateMilestone,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if !matches!(project.status.as_str(), "draft" | "planned") {
        return Err(ApiError::guard(
            "04_002_GUARD",
            "计划已锁定，不可再设定里程碑",
        ));
    }
    require_text("code", &input.code, 1, 48)?;
    require_text("title", &input.title, 1, 160)?;
    if input.criteria.is_empty() || input.criteria.iter().all(|c| c.trim().is_empty()) {
        return Err(ApiError::invalid_field("criteria", "达成条件不能为空"));
    }
    if !employee_active(tx, input.owner_id).await? {
        return Err(ApiError::invalid_field("owner_id", "负责人不存在或已离职"));
    }
    let weight = parse_decimal("weight", &input.weight, 4)?;
    let one = 1;
    if weight <= 0 || weight > one {
        return Err(ApiError::state_conflict(
            "04_002_WEIGHT",
            "权重须在 0 与 1 之间",
        ));
    }
    let existing: BigDecimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(weight), 0)::numeric(12,8) FROM pm_milestone WHERE project_id = $1 AND result IN ('pending', 'reached')",
    )
    .bind(project_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if existing + weight.clone() > one {
        return Err(ApiError::state_conflict(
            "04_002_WEIGHT",
            "权重合计不得超过 100%",
        ));
    }
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pm_milestone WHERE project_id = $1 AND code = $2)",
    )
    .bind(project_id)
    .bind(input.code.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::conflict("KEY_CONFLICT", "节点编号已存在"));
    }
    let criteria = input
        .criteria
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let milestone_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_milestone
            (project_id, code, title, owner_id, baseline_on, due_on, criteria, result, weight, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $5, $6, 'pending', $7, $8, $8)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.code.trim())
    .bind(input.title.trim())
    .bind(input.owner_id)
    .bind(input.due_on)
    .bind(criteria)
    .bind(&weight)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "milestone_set",
        &format!("设定里程碑 {}", input.code.trim()),
        Some(json!({"milestone_id": milestone_id, "code": input.code.trim(), "weight": weight.to_string()})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.milestone",
        "pm_milestone",
        Some(milestone_id),
        None,
        Some(json!({"project_id": project_id, "code": input.code.trim(), "weight": weight.to_string(), "due_on": input.due_on.to_string()})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"milestone_id": milestone_id}))
}

// ---------------------------------------------------------------------------
// API-04-003 登记项目需求
// ---------------------------------------------------------------------------

pub async fn create_requirement(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateRequirement,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if matches!(project.status.as_str(), "archived" | "ended") {
        return Err(ApiError::guard("04_003_GUARD", "项目已归档或终止"));
    }
    require_text("title", &input.title, 1, 180)?;
    require_text("detail", &input.detail, 1, 4000)?;
    if input.criteria.is_empty() || input.criteria.iter().all(|c| c.trim().is_empty()) {
        return Err(ApiError::state_conflict(
            "04_003_REQUIREMENT",
            "验收依据缺失",
        ));
    }
    let priority: i32 = input
        .priority
        .trim()
        .parse()
        .map_err(|_| ApiError::invalid_field("priority", "优先级须为整数"))?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pm_requirement WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let code = format!("RQ-{:04}", count + 1);
    let criteria = input
        .criteria
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let requirement_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_requirement
            (project_id, code, author_id, title, detail, criteria, priority, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8, $8)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(&code)
    .bind(ctx.principal.account_id)
    .bind(input.title.trim())
    .bind(input.detail.trim())
    .bind(criteria)
    .bind(priority)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "requirement_added",
        &format!("登记项目需求 {}：{}", code, input.title.trim()),
        Some(json!({"requirement_id": requirement_id, "code": code, "priority": priority})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.requirement",
        "pm_requirement",
        Some(requirement_id),
        None,
        Some(json!({"project_id": project_id, "code": code, "title": input.title.trim(), "priority": priority})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"requirement_id": requirement_id}))
}

// ---------------------------------------------------------------------------
// API-04-004 拆分项目任务
// ---------------------------------------------------------------------------

pub async fn create_task(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateTask,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if matches!(project.status.as_str(), "archived" | "ended") {
        return Err(ApiError::guard("04_004_GUARD", "项目已归档或终止"));
    }
    require_text("title", &input.title, 1, 180)?;
    if input.due_on < input.start_on {
        return Err(ApiError::invalid_field(
            "due_on",
            "截至日期不得早于开始日期",
        ));
    }
    let hours = parse_decimal("planned_hours", &input.planned_hours, 14)?;
    if hours < 0 {
        return Err(ApiError::invalid_field("planned_hours", "计划工时不得为负"));
    }
    if !employee_active(tx, input.owner_id).await? {
        return Err(ApiError::invalid_field("owner_id", "责任人不存在或已离职"));
    }
    let belongs = input.owner_id == project.manager_id
        || project_member_active(tx, project_id, input.owner_id, ctx.now).await?;
    if !belongs {
        return Err(ApiError::invalid_field(
            "owner_id",
            "负责人必须属于项目团队",
        ));
    }
    let depends = input.depends_ids.clone().unwrap_or_default();
    let mut uniq: Vec<Uuid> = Vec::new();
    for dep in &depends {
        if uniq.contains(dep) {
            return Err(ApiError::guard("04_004_DEPENDENCY", "前置依赖重复"));
        }
        uniq.push(*dep);
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pm_task WHERE id = $1 AND project_id = $2)",
        )
        .bind(dep)
        .bind(project_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::guard(
                "04_004_DEPENDENCY",
                "前置任务不存在或不属于本项目",
            ));
        }
    }
    let task_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_task
            (project_id, title, owner_id, planned_hours, start_on, due_on, progress, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 0, 'todo', $7, $7)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.title.trim())
    .bind(input.owner_id)
    .bind(&hours)
    .bind(input.start_on)
    .bind(input.due_on)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for dep in &uniq {
        sqlx::query(
            "INSERT INTO pm_dependency (task_id, depends_id, created_at, updated_at) VALUES ($1, $2, $3, $3)",
        )
        .bind(task_id)
        .bind(dep)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "task_created",
        &format!("拆分任务：{}", input.title.trim()),
        Some(json!({"task_id": task_id, "owner_id": input.owner_id, "depends_ids": uniq})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.task",
        "pm_task",
        Some(task_id),
        None,
        Some(json!({"project_id": project_id, "title": input.title.trim(), "owner_id": input.owner_id, "depends_ids": uniq})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"task_id": task_id}))
}

// ---------------------------------------------------------------------------
// API-04-005 登记工时
// ---------------------------------------------------------------------------

pub async fn create_worklog(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    task_id: Uuid,
    if_match: Option<&str>,
    input: &CreateWorklog,
) -> AppResult<Value> {
    let employee_id = staff_employee(ctx).await?;
    let task = sqlx::query_as::<_, (Uuid, Uuid, i64)>(
        "SELECT project_id, owner_id, row_version FROM pm_task WHERE id = $1 FOR UPDATE",
    )
    .bind(task_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, task.2)?;
    let project = load_project_plain(tx, task.0).await?;
    let is_member = employee_id == task.1
        || employee_id == project.manager_id
        || project_member_active(tx, project.id, employee_id, ctx.now).await?;
    if !is_member {
        return Err(ApiError::forbidden("仅任务成员可登记工时"));
    }
    if !matches!(
        project.status.as_str(),
        "planned" | "running" | "review" | "paused"
    ) {
        return Err(ApiError::state_conflict(
            "04_005_HOURS",
            "项目当前阶段不可登记工时",
        ));
    }
    require_text("content", &input.content, 1, 2000)?;
    let hours = parse_decimal("hours", &input.hours, 14)?;
    if hours <= 0 || hours > 24 {
        return Err(ApiError::state_conflict(
            "04_005_HOURS",
            "工时须大于 0 且不超过 24 小时",
        ));
    }
    if input.worked_on < project.plan_start || input.worked_on > project.plan_end {
        return Err(ApiError::state_conflict(
            "04_005_HOURS",
            "工作日期超出项目计划期间",
        ));
    }
    let day_total: BigDecimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(hours), 0)::numeric(20,6) FROM pm_worklog WHERE employee_id = $1 AND worked_on = $2",
    )
    .bind(employee_id)
    .bind(input.worked_on)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if day_total + hours.clone() > 24 {
        return Err(ApiError::state_conflict(
            "04_005_HOURS",
            "同一人员单日工时累计不得超过 24 小时",
        ));
    }
    let worklog_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_worklog
            (task_id, employee_id, worked_on, hours, content, billable, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, false, $6, $6)
        RETURNING id
        "#,
    )
    .bind(task_id)
    .bind(employee_id)
    .bind(input.worked_on)
    .bind(&hours)
    .bind(input.content.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("UPDATE pm_task SET updated_at = $2, row_version = row_version + 1 WHERE id = $1")
        .bind(task_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "worklog_added",
        &format!("登记工时 {hours} 小时"),
        Some(json!({"worklog_id": worklog_id, "task_id": task_id, "hours": hours.to_string(), "worked_on": input.worked_on.to_string()})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_task.worklog",
        "pm_worklog",
        Some(worklog_id),
        None,
        Some(json!({"task_id": task_id, "employee_id": employee_id, "worked_on": input.worked_on.to_string(), "hours": hours.to_string()})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"worklog_id": worklog_id}))
}

// ---------------------------------------------------------------------------
// API-04-006 登记交付风险
// ---------------------------------------------------------------------------

pub async fn create_risk(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateRisk,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if matches!(project.status.as_str(), "archived" | "ended") {
        return Err(ApiError::guard("04_006_GUARD", "项目已归档或终止"));
    }
    if !employee_active(tx, input.owner_id).await? {
        return Err(ApiError::state_conflict(
            "04_006_RISK_OWNER",
            "风险责任人无效，无人接管",
        ));
    }
    require_text("severity", &input.severity, 1, 16)?;
    if !severity_allowed(&input.severity) {
        return Err(ApiError::state_conflict(
            "04_006_SEVERITY",
            "严重度须为受控枚举值（低/中/高/阻断/严重/致命或 low/medium/high/critical 等）",
        ));
    }
    require_text("description", &input.description, 1, 2000)?;
    require_text("mitigation", &input.mitigation, 1, 2000)?;
    let risk_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_risk
            (project_id, owner_id, severity, description, mitigation, due_on, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.owner_id)
    .bind(input.severity.trim())
    .bind(input.description.trim())
    .bind(input.mitigation.trim())
    .bind(input.due_on)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "risk_added",
        &format!("登记风险：{}", input.description.trim().chars().take(80).collect::<String>()),
        Some(json!({"risk_id": risk_id, "owner_id": input.owner_id, "severity": input.severity.trim(), "due_on": input.due_on.to_string()})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.risk",
        "pm_risk",
        Some(risk_id),
        None,
        Some(json!({"project_id": project_id, "owner_id": input.owner_id, "severity": input.severity.trim(), "due_on": input.due_on.to_string()})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"risk_id": risk_id}))
}

// ---------------------------------------------------------------------------
// API-04-007 拟定范围变更
// ---------------------------------------------------------------------------

pub async fn create_change(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateChange,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if !matches!(
        project.status.as_str(),
        "planned" | "running" | "review" | "paused"
    ) {
        return Err(ApiError::guard(
            "04_007_BASELINE",
            "缺少已核基线，无法拟定变更",
        ));
    }
    let milestone_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pm_milestone WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if milestone_count == 0 {
        return Err(ApiError::guard(
            "04_007_BASELINE",
            "缺少已核基线，无法拟定变更",
        ));
    }
    require_text("scope", &input.after_spec.scope, 1, 4000)?;
    if input.after_spec.ends_on < project.plan_start {
        return Err(ApiError::invalid_field(
            "ends_on",
            "新结束日期不得早于项目计划开始",
        ));
    }
    for mid in &input.after_spec.milestones {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pm_milestone WHERE id = $1 AND project_id = $2)",
        )
        .bind(mid)
        .bind(project_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !exists {
            return Err(ApiError::invalid_field(
                "after_spec.milestones",
                "变更引用的里程碑不属于本项目",
            ));
        }
    }
    let delta = parse_signed_decimal("delta", &input.delta, 16, true)?;
    let delta = hope_contract::round2(&delta);
    // 原基线由服务端冻结
    let scopes: Vec<(String,)> = sqlx::query_as(
        "SELECT scope FROM pm_scope WHERE project_id = $1 AND released_at IS NULL ORDER BY created_at, id",
    )
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let milestones: Vec<(Uuid, String, NaiveDate)> = sqlx::query_as(
        "SELECT id, code, due_on FROM pm_milestone WHERE project_id = $1 ORDER BY baseline_on, code",
    )
    .bind(project_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let before_spec = json!({
        "scope": scopes.into_iter().map(|(s,)| s).collect::<Vec<_>>().join("\n"),
        "ends_on": project.plan_end.to_string(),
        "milestones": milestones.into_iter().map(|(id, code, due)| json!({"id": id, "code": code, "due_on": due.to_string()})).collect::<Vec<_>>()
    });
    let after_spec = json!({
        "scope": input.after_spec.scope.trim(),
        "ends_on": input.after_spec.ends_on.to_string(),
        "milestones": input.after_spec.milestones.iter().map(Uuid::to_string).collect::<Vec<_>>()
    });
    let request_no = new_pm_code("PMCH", ctx.now);
    let change_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_change
            (project_id, request_no, before_spec, after_spec, delta, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, 'draft', $6, $6)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(&request_no)
    .bind(&before_spec)
    .bind(&after_spec)
    .bind(&delta)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "change_drafted",
        &format!("拟定范围变更 {request_no}"),
        Some(json!({"change_id": change_id, "request_no": request_no, "delta": money(&delta)})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.change",
        "pm_change",
        Some(change_id),
        None,
        Some(json!({"project_id": project_id, "request_no": request_no, "delta": money(&delta), "status": "draft"})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"change_id": change_id}))
}

// ---------------------------------------------------------------------------
// API-04-008 登记缺陷
// ---------------------------------------------------------------------------

pub async fn create_defect(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateDefect,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if matches!(project.status.as_str(), "archived" | "ended") {
        return Err(ApiError::guard("04_008_GUARD", "项目已归档或终止"));
    }
    require_text("found_version", &input.found_version, 1, 64)?;
    require_text("environment", &input.environment, 1, 80)?;
    require_text("detail", &input.detail, 1, 4000)?;
    require_text("severity", &input.severity, 1, 16)?;
    if !severity_allowed(&input.severity) {
        return Err(ApiError::state_conflict(
            "04_008_SEVERITY",
            "严重度须为受控枚举值（低/中/高/阻断/严重/致命或 low/medium/high/critical 等）",
        ));
    }
    if !employee_active(tx, input.owner_id).await? {
        return Err(ApiError::invalid_field("owner_id", "责任人不存在或已离职"));
    }
    let delivery_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pm_delivery WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if delivery_count > 0 {
        let matches: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pm_delivery WHERE project_id = $1 AND code = $2)",
        )
        .bind(project_id)
        .bind(input.found_version.trim())
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !matches {
            return Err(ApiError::guard(
                "04_008_VERSION",
                "发现版本与项目交付版本不符",
            ));
        }
    }
    let defect_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_defect
            (project_id, found_version, environment, detail, severity, owner_id, status, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 'open', $7, $7)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.found_version.trim())
    .bind(input.environment.trim())
    .bind(input.detail.trim())
    .bind(input.severity.trim())
    .bind(input.owner_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "defect_added",
        &format!("登记缺陷（{}）", input.severity.trim()),
        Some(json!({"defect_id": defect_id, "severity": input.severity.trim(), "owner_id": input.owner_id, "found_version": input.found_version.trim()})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.defect",
        "pm_defect",
        Some(defect_id),
        None,
        Some(json!({"project_id": project_id, "severity": input.severity.trim(), "owner_id": input.owner_id, "found_version": input.found_version.trim()})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"defect_id": defect_id}))
}

// ---------------------------------------------------------------------------
// API-04-009 申请上线窗口
// ---------------------------------------------------------------------------

pub async fn create_deployment(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateDeployment,
) -> AppResult<Value> {
    let employee_id = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if !matches!(project.status.as_str(), "running" | "review") {
        return Err(ApiError::guard(
            "04_009_CHECKLIST",
            "项目当前阶段不可申请上线窗口",
        ));
    }
    require_text("rollback_plan", &input.rollback_plan, 1, 4000)?;
    if input.checklist.is_empty() {
        return Err(ApiError::guard("04_009_CHECKLIST", "上线检查清单不能为空"));
    }
    for item in &input.checklist {
        require_text("checklist.item", &item.item, 1, 160)?;
        if let Some(remark) = &item.remark {
            require_text("checklist.remark", remark, 0, 500)?;
        }
        if !item.passed {
            return Err(ApiError::guard(
                "04_009_CHECKLIST",
                "上线前置检查项未全部通过",
            ));
        }
    }
    if blocking_defects_open(tx, project_id).await? || blocking_risks_open(tx, project_id).await? {
        return Err(ApiError::guard(
            "04_009_CHECKLIST",
            "存在未关闭的阻断缺陷或阻断风险，禁止申请上线",
        ));
    }
    let checklist = serde_json::to_value(&input.checklist).unwrap_or_else(|_| json!([]));
    let deployment_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_deployment
            (project_id, operator_id, window_at, checklist, rollback_plan, result, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, 'planned', $6, $6)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(employee_id)
    .bind(input.window_at)
    .bind(checklist)
    .bind(input.rollback_plan.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "deployment_requested",
        &format!("申请上线窗口（{}）", input.window_at.to_rfc3339()),
        Some(json!({"deployment_id": deployment_id, "window_at": input.window_at.to_rfc3339()})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.deployment",
        "pm_deployment",
        Some(deployment_id),
        None,
        Some(json!({"project_id": project_id, "operator_id": employee_id, "window_at": input.window_at.to_rfc3339(), "result": "planned"})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"deployment_id": deployment_id}))
}

// ---------------------------------------------------------------------------
// API-04-010 登记交付版本
// ---------------------------------------------------------------------------

pub async fn create_delivery(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateDelivery,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if matches!(project.status.as_str(), "archived" | "ended") {
        return Err(ApiError::guard("04_010_GUARD", "项目已归档或终止"));
    }
    require_text("code", &input.code, 1, 48)?;
    if !hope_contract::service::file_ready(tx, input.file_id).await? {
        return Err(ApiError::state_conflict(
            "04_010_ARTIFACT",
            "交付文件未就绪，不可登记为交付物",
        ));
    }
    let max_rev: Option<i32> = sqlx::query_scalar(
        "SELECT MAX(revision) FROM pm_delivery WHERE project_id = $1 AND code = $2",
    )
    .bind(project_id)
    .bind(input.code.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let revision = max_rev.unwrap_or(0) + 1;
    let delivery_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_delivery
            (project_id, code, revision, file_id, visible, delivered_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, false, $5, $5, $5)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.file_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "delivery_registered",
        &format!("登记交付版本 {} v{revision}", input.code.trim()),
        Some(json!({"delivery_id": delivery_id, "code": input.code.trim(), "revision": revision, "file_id": input.file_id})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.delivery",
        "pm_delivery",
        Some(delivery_id),
        None,
        Some(json!({"project_id": project_id, "code": input.code.trim(), "revision": revision, "file_id": input.file_id})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"delivery_id": delivery_id, "revision": revision}))
}

// ---------------------------------------------------------------------------
// API-04-011 发起验收
// ---------------------------------------------------------------------------

pub async fn create_acceptance(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateAcceptance,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if !matches!(project.status.as_str(), "running" | "review") {
        return Err(ApiError::guard(
            "04_011_ACCEPTANCE",
            "项目当前阶段不可发起验收",
        ));
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pm_acceptance WHERE project_id = $1 AND conclusion = 'pending')",
    )
    .bind(project_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if pending {
        return Err(ApiError::guard("04_011_ACCEPTANCE", "存在未决验收轮次"));
    }
    if input.delivery_ids.is_empty() {
        return Err(ApiError::invalid_field(
            "delivery_ids",
            "交付版本清单不能为空",
        ));
    }
    let mut uniq: Vec<Uuid> = Vec::new();
    for did in &input.delivery_ids {
        if uniq.contains(did) {
            return Err(ApiError::invalid_field("delivery_ids", "交付版本重复"));
        }
        uniq.push(*did);
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pm_delivery WHERE id = $1 AND project_id = $2)",
        )
        .bind(did)
        .bind(project_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field(
                "delivery_ids",
                "交付版本不存在或不属于本项目",
            ));
        }
    }
    if let Some(mid) = input.milestone_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pm_milestone WHERE id = $1 AND project_id = $2)",
        )
        .bind(mid)
        .bind(project_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field(
                "milestone_id",
                "关联节点不存在或不属于本项目",
            ));
        }
    }
    let round_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(round_no), 0) + 1 FROM pm_acceptance WHERE project_id = $1",
    )
    .bind(project_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let request_no = new_pm_code("PA", ctx.now);
    // 冻结本次交付清单（版本、编码、文件）
    let mut items = Vec::new();
    for did in &uniq {
        let row: (String, i32, Uuid) =
            sqlx::query_as("SELECT code, revision, file_id FROM pm_delivery WHERE id = $1")
                .bind(did)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        items.push(json!({
            "delivery_id": did,
            "code": row.0,
            "revision": row.1,
            "file_id": row.2
        }));
    }
    let manifest = json!({
        "milestone_id": input.milestone_id,
        "due_on": input.due_on.to_string(),
        "items": items
    });
    // 冻结授权验收人：优先项目客户验收联系人对应的启用成员，其次项目客户成员（授予验收范围者）
    // 仅可从 pm_member.rights 含 acceptance 披露 scope 的成员中冻结。
    let candidates: Vec<(Uuid, Value)> = sqlx::query_as(
        r#"
        SELECT m.id, pm.rights
        FROM pm_member pm
        JOIN iam_member m ON m.id = pm.member_id
        WHERE pm.project_id = $1 AND pm.member_id IS NOT NULL
          AND pm.starts_at <= $2 AND (pm.ends_at IS NULL OR pm.ends_at > $2)
          AND m.customer_id = $3 AND m.state = 'active'
        ORDER BY
          CASE WHEN m.contact_id IS NOT NULL AND m.contact_id = $4 THEN 0 ELSE 1 END,
          pm.starts_at, m.id
        "#,
    )
    .bind(project_id)
    .bind(ctx.now)
    .bind(project.customer_id)
    .bind(project.acceptance_contact_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let reviewer_id: Option<Uuid> = candidates
        .into_iter()
        .find(|(_, rights)| crate::portal::scope_permits(rights, "acceptance"))
        .map(|(id, _)| id);
    let acceptance_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_acceptance
            (project_id, milestone_id, request_no, round_no, requested_at, due_on, manifest,
             conclusion, reviewer_id, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8, $5, $5)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.milestone_id)
    .bind(&request_no)
    .bind(round_no)
    .bind(ctx.now)
    .bind(input.due_on)
    .bind(&manifest)
    .bind(reviewer_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for did in &uniq {
        sqlx::query(
            "INSERT INTO pm_accept_item (acceptance_id, delivery_id, created_at, updated_at) VALUES ($1, $2, $3, $3)",
        )
        .bind(acceptance_id)
        .bind(did)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        // 开放验收即对授权客户开放对应交付版本（客户可见）
        sqlx::query(
            "UPDATE pm_delivery SET visible = true, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(did)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "acceptance_requested",
        &format!("发起第 {round_no} 轮验收"),
        Some(json!({"acceptance_id": acceptance_id, "round_no": round_no, "due_on": input.due_on.to_string(), "milestone_id": input.milestone_id})),
        true,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.acceptance",
        "pm_acceptance",
        Some(acceptance_id),
        None,
        Some(json!({"project_id": project_id, "round_no": round_no, "due_on": input.due_on.to_string(), "delivery_ids": uniq, "reviewer_id": reviewer_id})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"acceptance_id": acceptance_id, "round_no": round_no}))
}

// ---------------------------------------------------------------------------
// API-04-015 登记售后移交
// ---------------------------------------------------------------------------

pub async fn create_handover(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateHandover,
) -> AppResult<Value> {
    let employee_id = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if input.group_id.is_nil() {
        return Err(ApiError::state_conflict(
            "04_015_HANDOVER",
            "接收服务组无效",
        ));
    }
    if !hope_contract::service::file_ready(tx, input.package_id).await? {
        return Err(ApiError::state_conflict(
            "04_015_HANDOVER",
            "移交材料未就绪或资料不完整",
        ));
    }
    if !matches!(project.status.as_str(), "review" | "accepted") {
        return Err(ApiError::state_conflict(
            "04_015_HANDOVER",
            "项目尚未进入验收/通过阶段，不可登记售后移交",
        ));
    }
    // A 口径（无独立接收接口）：登记时材料就绪即记录服务组接收人与时间（receipt=accepted）
    let handover_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO pm_handover
            (project_id, group_id, package_id, sender_id, receiver_id, accepted_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $4, $5, $5, $5)
        RETURNING id
        "#,
    )
    .bind(project_id)
    .bind(input.group_id)
    .bind(input.package_id)
    .bind(employee_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "handover_registered",
        "登记售后移交并记录接收",
        Some(json!({"handover_id": handover_id, "group_id": input.group_id, "package_id": input.package_id})),
        false,
    )
    .await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.handover",
        "pm_handover",
        Some(handover_id),
        None,
        Some(json!({"project_id": project_id, "group_id": input.group_id, "package_id": input.package_id, "receiver_id": employee_id})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"handover_id": handover_id}))
}

// ---------------------------------------------------------------------------
// API-04-019 新建项目模板
// ---------------------------------------------------------------------------

pub async fn create_template(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateTemplate,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    require_text("code", &input.code, 1, 48)?;
    require_text("name", &input.name, 1, 100)?;
    let Some(obj) = input.spec.as_object() else {
        return Err(ApiError::state_conflict(
            "04_019_CONSTRAINT",
            "模板 spec 须为对象",
        ));
    };
    let phases_ok = obj
        .get("phases")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            !a.is_empty()
                && a.iter()
                    .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
        });
    let duration_ok = obj
        .get("duration_days")
        .and_then(Value::as_i64)
        .is_some_and(|d| d >= 0);
    let tasks_ok = obj.get("tasks").and_then(Value::as_array).is_some();
    let acceptance_ok = obj
        .get("acceptance")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    if !phases_ok || !duration_ok || !tasks_ok || !acceptance_ok {
        return Err(ApiError::state_conflict(
            "04_019_CONSTRAINT",
            "模板须包含阶段顺序、时长、任务与验收条件",
        ));
    }
    let max_rev: Option<i32> =
        sqlx::query_scalar("SELECT MAX(revision) FROM pm_template WHERE code = $1")
            .bind(input.code.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let revision = max_rev.unwrap_or(0) + 1;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO pm_template (code, revision, name, spec, active, created_at, updated_at) VALUES ($1, $2, $3, $4, false, $5, $5) RETURNING id",
    )
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.name.trim())
    .bind(&input.spec)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| match e.as_database_error().map(|d| d.code().map(|c| c.to_string())) {
        Some(Some(code)) if code == "23505" => {
            ApiError::conflict("04_019_DUPLICATE", "模板业务键重复")
        }
        _ => ApiError::internal(e),
    })?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_template.create",
        "pm_template",
        Some(id),
        None,
        Some(json!({"code": input.code.trim(), "revision": revision, "name": input.name.trim(), "active": false})),
        ctx.entity_id,
        None,
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

// ---------------------------------------------------------------------------
// API-04-020 修改交付项目基础资料
// ---------------------------------------------------------------------------

pub async fn patch_project(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchProject,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, id).await?;
    check_if_match(true, if_match, project.row_version)?;
    if input.name.is_none() && input.plan_start.is_none() && input.plan_end.is_none() {
        return Err(ApiError::state_conflict("04_020_EMPTY", "无变更字段"));
    }
    if !matches!(project.status.as_str(), "draft" | "planned") {
        return Err(ApiError::guard(
            "04_020_LOCKED",
            "资料已冻结，仅立项/计划阶段可修改",
        ));
    }
    let name = match &input.name {
        Some(n) => {
            require_text("name", n, 1, 180)?;
            n.trim().to_string()
        }
        None => project.name.clone(),
    };
    let plan_start = input.plan_start.unwrap_or(project.plan_start);
    let plan_end = input.plan_end.unwrap_or(project.plan_end);
    if plan_end < plan_start {
        return Err(ApiError::invalid_field(
            "plan_end",
            "计划结束不得早于计划开始",
        ));
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_project SET name = $2, plan_start = $3, plan_end = $4, updated_at = $5, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(&name)
    .bind(plan_start)
    .bind(plan_end)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.update",
        "pm_project",
        Some(id),
        Some(json!({"name": project.name, "plan_start": project.plan_start.to_string(), "plan_end": project.plan_end.to_string()})),
        Some(json!({"name": name, "plan_start": plan_start.to_string(), "plan_end": plan_end.to_string()})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"id": id, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// API-04-021 修改项目任务基础资料
// ---------------------------------------------------------------------------

pub async fn patch_task(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &PatchTask,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let task = sqlx::query_as::<_, (Uuid, String, String, i64)>(
        "SELECT project_id, title, state, row_version FROM pm_task WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, task.3)?;
    let Some(title) = &input.title else {
        return Err(ApiError::state_conflict("04_021_EMPTY", "无变更字段"));
    };
    require_text("title", title, 1, 180)?;
    let project = load_project_plain(tx, task.0).await?;
    if matches!(task.2.as_str(), "done" | "cancelled")
        || matches!(project.status.as_str(), "archived" | "ended")
    {
        return Err(ApiError::guard("04_021_LOCKED", "任务或项目资料已冻结"));
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_task SET title = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(title.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_task.update",
        "pm_task",
        Some(id),
        Some(json!({"title": task.1})),
        Some(json!({"title": title.trim()})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    Ok(json!({"id": id, "row_version": rv}))
}

// ---------------------------------------------------------------------------
// 人工流转：模板（SM0404-1）
// ---------------------------------------------------------------------------

pub async fn transition_template(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (bool, Value, i64)>(
        "SELECT active, spec, row_version FROM pm_template WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    let cur = if row.0 { "true" } else { "false" };
    let api_no = match act.as_str() {
        "sm0404-1-a01" => "030",
        "sm0404-1-a02" => "031",
        _ => return Err(ApiError::state_conflict("04_030_STATE", "未知动作编码")),
    };
    let edge = find_transition(&SM0404_1, cur, &act).ok_or_else(|| {
        ApiError::state_conflict(format!("04_{api_no}_STATE"), "当前状态无适用边")
    })?;
    if act == "sm0404-1-a01" && row.1.get("phases").and_then(Value::as_array).is_none() {
        return Err(ApiError::guard(
            "04_030_GUARD",
            "模板参数及依赖无效，不可启用",
        ));
    }
    let new_active = edge.to == "true";
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_template SET active = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(new_active)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_template.{act}"),
        "pm_template",
        Some(id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "reason": input.reason.trim()})),
        ctx.entity_id,
        None,
    )
    .await?;
    Ok(json!({
        "id": id,
        "active": new_active,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：交付项目（SM0401-1）
// ---------------------------------------------------------------------------

pub async fn transition_project(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    let project = load_project_for_update(tx, id).await?;
    check_if_match(true, if_match, project.row_version)?;
    require_text("reason", &input.reason, 1, 500)?;
    let evidence_ids = input.evidence_ids.clone().unwrap_or_default();
    let api_no = match act.as_str() {
        "sm0401-1-a01" => "022",
        "sm0401-1-a02" => "023",
        "sm0401-1-a03" => "024",
        "sm0401-1-a05" => "025",
        "sm0401-1-a06" => "026",
        "sm0401-1-a07" => "027",
        "sm0401-1-a08" => "028",
        "sm0401-1-a09" | "sm0401-1-a10" | "sm0401-1-a11" | "sm0401-1-a12" | "sm0401-1-a13" => "029",
        _ => return Err(ApiError::state_conflict("04_022_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let guard_err = |msg: &str| ApiError::guard(format!("04_{api_no}_GUARD"), msg);
    let ev_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_EVIDENCE"), msg);
    let target = approval_target(tx, &project, "pm_project", project.id, ctx.now).await?;

    // 终止接口同时承载 A09–A13：按当前状态匹配对应来源边
    let edge_code: String = if api_no == "029" {
        let candidates = [
            "SM0401-1-A09",
            "SM0401-1-A10",
            "SM0401-1-A11",
            "SM0401-1-A12",
            "SM0401-1-A13",
        ];
        candidates
            .iter()
            .find(|c| find_transition(&SM0401_1, &project.status, c).is_some())
            .map(|s| s.to_string())
            .ok_or_else(|| state_err("当前状态无适用边"))?
    } else {
        act.to_ascii_uppercase()
    };
    let edge = find_transition(&SM0401_1, &project.status, &edge_code)
        .ok_or_else(|| state_err("当前状态无适用边"))?;
    authorize_project_transition(tx, ctx, &project, &edge_code).await?;

    let mut changes = json!({});
    let mut audit_after = json!({"status": edge.to, "reason": input.reason.trim()});
    match edge_code.as_str() {
        "SM0401-1-A01" => {
            let scope_count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM pm_scope WHERE project_id = $1 AND released_at IS NULL",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let dup_scope: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pm_scope WHERE project_id = $1 AND released_at IS NULL GROUP BY line_id HAVING COUNT(*) > 1)",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if scope_count == 0 || dup_scope {
                return Err(guard_err("范围分配缺失或重复，不可编制计划"));
            }
            changes = json!({"scope_count": scope_count});
        }
        "SM0401-1-A02" => {
            let weight_sum: BigDecimal = sqlx::query_scalar(
                "SELECT COALESCE(SUM(weight), 0)::numeric(12,8) FROM pm_milestone WHERE project_id = $1 AND result IN ('pending', 'reached')",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if weight_sum != 1 {
                return Err(guard_err("里程碑权重合计须为 100% 方可开工"));
            }
            let contract = sqlx::query_as::<_, (String, Option<DateTime<Utc>>)>(
                "SELECT legal_state, effective_at FROM ct_contract WHERE id = $1",
            )
            .bind(project.contract_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(|| guard_err("主合同不存在"))?;
            let version_row: Option<(Uuid, Value)> = sqlx::query_as(
                "SELECT id, effective_rule FROM ct_version WHERE contract_id = $1 ORDER BY (state = 'active') DESC, revision DESC LIMIT 1",
            )
            .bind(project.contract_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let effective_rule = version_row.as_ref().map(|(_, rule)| rule.clone());
            let first_required = effective_rule.as_ref().is_some_and(|r| {
                r.get("first_amount")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty())
                    || r.get("events").and_then(Value::as_array).is_some_and(|a| {
                        a.iter().any(|e| {
                            let s = e.as_str().unwrap_or("");
                            let lower = s.to_ascii_lowercase();
                            s.contains("首款")
                                || lower.contains("first")
                                || lower.contains("payment")
                        })
                    })
            });
            let basis: Vec<String> = match &version_row {
                Some((version_id, _)) => sqlx::query_scalar(
                    "SELECT condition_key FROM ct_effect_basis WHERE version_id = $1",
                )
                .bind(version_id)
                .fetch_all(&mut **tx)
                .await
                .map_err(ApiError::internal)?,
                None => Vec::new(),
            };
            let contract_effective = contract.0 == "active";
            if !contract_effective && project.early_approval_id.is_none() {
                return Err(guard_err("主合同未生效且未取得例外开工批准"));
            }
            if let Some(eid) = project.early_approval_id {
                // 例外开工批准在立项时已按审批模型校验并一次性消费
                let consumed: Option<(String, Option<Uuid>)> =
                    sqlx::query_as("SELECT state, consumed_by FROM wf_instance WHERE id = $1")
                        .bind(eid)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                match consumed {
                    Some((state, Some(_))) if state == "approved" => {}
                    _ => return Err(ev_err("提前开工批准无效或未消费")),
                }
            }
            // A 口径（CT-05）：首款/开工口径只写事实，不建应收、不改财务
            changes = json!({
                "contract_id": project.contract_id,
                "contract_legal_state": contract.0,
                "contract_effective_at": contract.1,
                "first_payment_required": first_required,
                "effect_basis_conditions": basis,
                "early_approval_id": project.early_approval_id,
                "early_limit": project.early_limit,
                "weight_sum": weight_sum.to_string()
            });
            audit_after["first_payment_required"] = json!(first_required);
            audit_after["early_approval_id"] = json!(project.early_approval_id);
            sqlx::query(
                "UPDATE pm_project SET started_at = $2 WHERE id = $1 AND started_at IS NULL",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        "SM0401-1-A03" => {
            let deliveries: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM pm_delivery WHERE project_id = $1 AND delivered_at IS NOT NULL")
                    .bind(id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if deliveries == 0 {
                return Err(guard_err("必交交付物缺失，不可发起整体验收"));
            }
            if blocking_defects_open(tx, id).await? || blocking_risks_open(tx, id).await? {
                return Err(guard_err("存在未关闭的阻断缺陷或阻断风险，不可提验"));
            }
            changes = json!({"frozen_delivery_count": deliveries});
        }
        "SM0401-1-A05" => {
            let conclusion = input
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::invalid_field("conclusion", "通过结论必填"))?;
            require_text("conclusion", conclusion, 1, 1000)?;
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_project",
                id,
                "sm0401-1-a05",
                project.row_version,
                &target,
                "04_025_EVIDENCE",
            )
            .await?;
            // 整体核准：最新整体验收轮次须通过；线上客户确认或线下凭据+双人复核
            let acc = sqlx::query_as::<
                _,
                (
                    Uuid,
                    Option<Uuid>,
                    String,
                    Option<Uuid>,
                    Option<Uuid>,
                    Option<Uuid>,
                ),
            >(
                r#"
                SELECT id, milestone_id, conclusion, reviewer_id, signed_file_id, verified_by
                FROM pm_acceptance WHERE project_id = $1 AND milestone_id IS NULL
                ORDER BY round_no DESC LIMIT 1
                "#,
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let Some((
                acc_id,
                acc_milestone_id,
                conclusion_state,
                reviewer_id,
                signed_file_id,
                verified_by,
            )) = acc
            else {
                return Err(guard_err("缺少整体验收轮次"));
            };
            if conclusion_state == "passed" {
                if reviewer_id.is_none() {
                    let Some(proof) = signed_file_id else {
                        return Err(guard_err("验收通过缺少有权确认人或线下凭据"));
                    };
                    let Some(verifier) = verified_by else {
                        return Err(ev_err("线下验收凭据缺少复核人，缺复核一律拒绝"));
                    };
                    if verifier == project.manager_id {
                        return Err(ev_err("线下验收复核人不得为项目经理本人"));
                    }
                    if !verifier_eligible(tx, verifier, ctx.now).await? {
                        return Err(ev_err("线下验收复核人须为在职且有项目验收权限的员工"));
                    }
                    if !hope_contract::service::file_ready(tx, proof).await? {
                        return Err(ev_err("线下验收凭据文件无效"));
                    }
                }
                // 与在线通过路径一致：同事务写验收节点事实、CT-06 触发/通知/待办（事件键幂等）
                on_acceptance_passed(tx, ctx, &project, acc_id, acc_milestone_id).await?;
            } else if conclusion_state == "pending" {
                // 线下补签路径：须双人复核且复核人非项目经理；缺复核一律拒绝
                let Some(proof) = signed_file_id else {
                    return Err(guard_err("整体验收尚未通过"));
                };
                let Some(verifier) = verified_by else {
                    return Err(ev_err("线下验收凭据缺少复核人，缺复核一律拒绝"));
                };
                if verifier == project.manager_id {
                    return Err(ev_err("线下验收复核人不得为项目经理本人"));
                }
                if !verifier_eligible(tx, verifier, ctx.now).await? {
                    return Err(ev_err("线下验收复核人须为在职且有项目验收权限的员工"));
                }
                if !hope_contract::service::file_ready(tx, proof).await? {
                    return Err(ev_err("线下验收凭据文件无效"));
                }
                let operator = staff_employee(ctx).await?;
                if verifier == operator {
                    return Err(ev_err("复核人不得为本次确认人"));
                }
                sqlx::query(
                    "UPDATE pm_acceptance SET conclusion = 'passed', decided_at = $2, comment = COALESCE(comment, $3), updated_at = $2, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(acc_id)
                .bind(ctx.now)
                .bind(conclusion)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                write_pm_event(
                    tx,
                    ctx,
                    id,
                    "acceptance_passed",
                    "线下验收凭据经双人复核确认通过",
                    Some(
                        json!({"acceptance_id": acc_id, "offline": true, "verified_by": verifier}),
                    ),
                    true,
                )
                .await?;
                // 与在线通过路径一致：同事务写验收节点事实、CT-06 触发/通知/待办（事件键幂等）
                on_acceptance_passed(tx, ctx, &project, acc_id, acc_milestone_id).await?;
            } else {
                return Err(guard_err("整体验收未通过"));
            }
            sqlx::query(
                "UPDATE pm_project SET completed_at = $2 WHERE id = $1 AND completed_at IS NULL",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            // 先落项目通过状态，供履约待办完成判断读取全部通过项目（最终 UPDATE 幂等覆盖同一值）
            sqlx::query("UPDATE pm_project SET status = 'accepted' WHERE id = $1")
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            // 验收通过后按标的累计交付量完成合同项目类履约待办（全部项目交付量满足时）
            if let Some((version_id, _, _)) =
                pm_link::active_version_terms(tx, project.contract_id).await?
            {
                let lines: Vec<Uuid> = sqlx::query_scalar(
                    "SELECT line_id FROM pm_scope WHERE project_id = $1 AND released_at IS NULL",
                )
                .bind(id)
                .fetch_all(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                for line_id in lines {
                    pm_link::complete_project_job_if_done(
                        tx,
                        project.contract_id,
                        version_id,
                        line_id,
                        ctx.now,
                    )
                    .await?;
                }
            }
            changes = json!({"conclusion": conclusion, "completed_at": ctx.now});
            audit_after["conclusion"] = json!(conclusion);
        }
        "SM0401-1-A06" => {
            let handover_ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pm_handover WHERE project_id = $1 AND accepted_at IS NOT NULL)",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !handover_ok {
                return Err(guard_err("售后移交未完成，不可归档"));
            }
            if blocking_defects_open(tx, id).await? {
                return Err(guard_err("存在未关闭的阻断缺陷，遗留未核清"));
            }
            sqlx::query(
                "UPDATE pm_project SET archived_at = $2 WHERE id = $1 AND archived_at IS NULL",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            changes = json!({"archived_at": ctx.now});
        }
        "SM0401-1-A07" => {
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_project",
                id,
                "sm0401-1-a07",
                project.row_version,
                &target,
                "04_027_EVIDENCE",
            )
            .await?;
            changes = json!({"paused_until": input.until, "preserved_status": project.status});
            audit_after["until"] = json!(input.until);
        }
        "SM0401-1-A08" => {
            changes = json!({"resumed_at": ctx.now});
        }
        "SM0401-1-A09" | "SM0401-1-A10" | "SM0401-1-A11" | "SM0401-1-A12" | "SM0401-1-A13" => {
            let undelivered: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM pm_milestone WHERE project_id = $1 AND result IN ('pending', 'revoked')",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let pending_acceptances: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM pm_acceptance WHERE project_id = $1 AND conclusion = 'pending'",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            changes = json!({
                "from_status": project.status,
                "undelivered_milestones": undelivered,
                "pending_acceptances": pending_acceptances,
                "pending_acceptance_warning": if pending_acceptances > 0 {
                    Some("项目存在未决验收轮次，终止后客户不可在线确认")
                } else {
                    None
                },
                "evidence_ids": evidence_ids,
                "reason": input.reason.trim()
            });
        }
        _ => return Err(state_err("不支持的动作")),
    }

    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_project SET status = $2, updated_at = $3, row_version = $4 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .bind(project.row_version + 1)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_project.{act}"),
        "pm_project",
        Some(id),
        Some(json!({"status": project.status})),
        Some(audit_after),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    let published = matches!(
        edge_code.as_str(),
        "SM0401-1-A03" | "SM0401-1-A05" | "SM0401-1-A07" | "SM0401-1-A08"
    );
    write_pm_event(
        tx,
        ctx,
        id,
        "project_status_changed",
        input.reason.trim(),
        Some(json!({"from": project.status, "to": edge.to, "action_code": edge_code, "history_id": audit_id, "facts": changes})),
        published,
    )
    .await?;
    Ok(json!({
        "id": id,
        "status": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：里程碑（SM0405-1）
// ---------------------------------------------------------------------------

pub async fn transition_milestone(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, String, String, String, Option<Uuid>, i64)>(
        "SELECT project_id, code, title, result, weight::text, proof_id, row_version FROM pm_milestone WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.6)?;
    let project = load_project_plain(tx, row.0).await?;
    let api_no = match act.as_str() {
        "sm0405-1-a01" => "032",
        "sm0405-1-a02" => "033",
        "sm0405-1-a03" => "034",
        _ => return Err(ApiError::state_conflict("04_032_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let guard_err = |msg: &str| ApiError::guard(format!("04_{api_no}_GUARD"), msg);
    let edge =
        find_transition(&SM0405_1, &row.3, &act).ok_or_else(|| state_err("当前状态无适用边"))?;
    let target = approval_target(tx, &project, "pm_milestone", id, ctx.now).await?;
    let evidence_ids = input.evidence_ids.clone().unwrap_or_default();
    let mut proof_id = row.5;
    let mut changes = json!({"result": edge.to, "weight": row.4});
    match act.as_str() {
        "sm0405-1-a01" => {
            let conclusion = input
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::invalid_field("conclusion", "达成结论必填"))?;
            require_text("conclusion", conclusion, 1, 1000)?;
            let Some(ready) = ready_evidence(tx, &evidence_ids).await? else {
                return Err(guard_err("节点完成缺少有效凭据"));
            };
            proof_id = Some(ready);
            sqlx::query("UPDATE pm_milestone SET confirmed_at = $2, proof_id = $3 WHERE id = $1")
                .bind(id)
                .bind(ctx.now)
                .bind(ready)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            changes["proof_id"] = json!(ready);
            changes["conclusion"] = json!(conclusion);
            changes["confirmed_at"] = json!(ctx.now);
            // 先落达成状态，供节点触发条件读取（最终 UPDATE 幂等覆盖同一值）
            sqlx::query("UPDATE pm_milestone SET result = 'reached' WHERE id = $1")
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            // 节点触发事实（合同生效版本）：里程碑事实 + 约定收款节点核查
            let node_facts = json!({
                "project_id": project.id,
                "contract_id": project.contract_id,
                "milestone_id": id,
                "code": row.1,
                "title": row.2,
                "weight": row.4,
                "proof_id": ready,
                "conclusion": conclusion
            });
            write_node_fact_for_contract(
                tx,
                ctx,
                project.contract_id,
                &format!("pm_node:milestone:{id}:reached"),
                "milestone",
                node_facts,
            )
            .await?;
            let extra = json!({
                "project_id": project.id,
                "milestone_id": id,
                "milestone_text": format!("{} {}", row.1, row.2)
            });
            let triggered = evaluate_contract_triggers(
                tx,
                ctx,
                project.contract_id,
                TriggerMatcher::MilestoneText(format!("{} {}", row.1, row.2)),
                "pm_milestone",
                &extra,
            )
            .await?;
            if !triggered.is_empty() {
                changes["installments_triggered"] = json!(triggered);
            }
        }
        "sm0405-1-a02" | "sm0405-1-a03" => {
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_milestone",
                id,
                &act,
                row.6,
                &target,
                if api_no == "033" {
                    "04_033_EVIDENCE"
                } else {
                    "04_034_EVIDENCE"
                },
            )
            .await?;
            if act == "sm0405-1-a02" && proof_id.is_none() {
                // 已达成的节点应保留原凭据；无凭据仍允许撤销但记录事实
                changes["proof_missing"] = json!(true);
            }
            if act == "sm0405-1-a02" {
                let extra = json!({
                    "project_id": project.id,
                    "milestone_id": id,
                    "milestone_text": format!("{} {}", row.1, row.2)
                });
                let adjusted = adjust_contract_triggers(
                    tx,
                    ctx,
                    project.contract_id,
                    TriggerMatcher::MilestoneText(format!("{} {}", row.1, row.2)),
                    &format!("m:{}:r", id.simple()),
                    &extra,
                )
                .await?;
                if !adjusted.is_empty() {
                    changes["installments_adjusted"] = json!(adjusted);
                }
            }
        }
        _ => return Err(state_err("不支持的动作")),
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_milestone SET result = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let _ = proof_id;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_milestone.{act}"),
        "pm_milestone",
        Some(id),
        Some(json!({"result": row.3})),
        Some(json!({"result": edge.to, "reason": input.reason.trim(), "facts": changes})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "milestone_status_changed",
        input.reason.trim(),
        Some(json!({"milestone_id": id, "from": row.3, "to": edge.to, "action_code": act, "history_id": audit_id, "facts": changes})),
        act == "sm0405-1-a01",
    )
    .await?;
    Ok(json!({
        "id": id,
        "result": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：项目需求（SM0406-1）
// ---------------------------------------------------------------------------

pub async fn transition_requirement(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, String, String, String, i64)>(
        "SELECT project_id, code, title, detail, state, row_version FROM pm_requirement WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.5)?;
    let project = load_project_plain(tx, row.0).await?;
    let api_no = match act.as_str() {
        "sm0406-1-a01" => "035",
        "sm0406-1-a02" => "036",
        "sm0406-1-a03" => "037",
        _ => return Err(ApiError::state_conflict("04_035_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let edge =
        find_transition(&SM0406_1, &row.4, &act).ok_or_else(|| state_err("当前状态无适用边"))?;
    let target = approval_target(tx, &project, "pm_requirement", id, ctx.now).await?;
    let mut changes = json!({"state": edge.to});
    match act.as_str() {
        "sm0406-1-a01" => {
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_requirement",
                id,
                &act,
                row.5,
                &target,
                "04_035_EVIDENCE",
            )
            .await?;
            // 核准后拆任务（按需求标题生成初始任务，责任人=项目经理）
            let task_id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO pm_task
                    (project_id, requirement_id, title, owner_id, planned_hours, start_on, due_on, progress, state, created_at, updated_at)
                VALUES ($1, $2, $3, $4, 0, $5, $6, 0, 'todo', $7, $7)
                RETURNING id
                "#,
            )
            .bind(project.id)
            .bind(id)
            .bind(format!("拆解需求：{}", row.2.trim()))
            .bind(project.manager_id)
            .bind(today_beijing(ctx.now))
            .bind(project.plan_end.max(today_beijing(ctx.now)))
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            changes["task_id"] = json!(task_id);
        }
        "sm0406-1-a02" => {
            // 超范围转变更：创建项目变更草稿（费用差额待评估）
            let scopes: Vec<(String,)> = sqlx::query_as(
                "SELECT scope FROM pm_scope WHERE project_id = $1 AND released_at IS NULL ORDER BY created_at, id",
            )
            .bind(project.id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let milestones: Vec<(Uuid, String, NaiveDate)> = sqlx::query_as(
                "SELECT id, code, due_on FROM pm_milestone WHERE project_id = $1 ORDER BY baseline_on, code",
            )
            .bind(project.id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let before_spec = json!({
                "scope": scopes.into_iter().map(|(s,)| s).collect::<Vec<_>>().join("\n"),
                "ends_on": project.plan_end.to_string(),
                "milestones": milestones.into_iter().map(|(mid, code, due)| json!({"id": mid, "code": code, "due_on": due.to_string()})).collect::<Vec<_>>()
            });
            let after_spec = json!({
                "scope": row.3.chars().take(4000).collect::<String>(),
                "ends_on": project.plan_end.to_string(),
                "milestones": []
            });
            let request_no = new_pm_code("PMCH", ctx.now);
            let change_id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO pm_change
                    (project_id, request_no, requirement_id, before_spec, after_spec, delta, status, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, 0, 'draft', $6, $6)
                RETURNING id
                "#,
            )
            .bind(project.id)
            .bind(&request_no)
            .bind(id)
            .bind(&before_spec)
            .bind(&after_spec)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            changes["change_id"] = json!(change_id);
            changes["request_no"] = json!(request_no);
        }
        "sm0406-1-a03" => {
            changes["reason"] = json!(input.reason.trim());
        }
        _ => return Err(state_err("不支持的动作")),
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_requirement SET state = $2, reason = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(input.reason.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_requirement.{act}"),
        "pm_requirement",
        Some(id),
        Some(json!({"state": row.4})),
        Some(json!({"state": edge.to, "reason": input.reason.trim(), "facts": changes})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "requirement_status_changed",
        input.reason.trim(),
        Some(json!({"requirement_id": id, "from": row.4, "to": edge.to, "action_code": act, "history_id": audit_id, "facts": changes})),
        false,
    )
    .await?;
    Ok(json!({
        "id": id,
        "state": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：项目任务（SM0407-1）
// ---------------------------------------------------------------------------

pub async fn transition_task(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let employee_id = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, String, i64)>(
        "SELECT project_id, owner_id, title, state, row_version FROM pm_task WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.4)?;
    let project = load_project_plain(tx, row.0).await?;
    let api_no = match act.as_str() {
        "sm0407-1-a01" => "038",
        "sm0407-1-a02" => "039",
        "sm0407-1-a03" => "040",
        "sm0407-1-a04" => "041",
        "sm0407-1-a05" => "042",
        "sm0407-1-a06" => "043",
        "sm0407-1-a07" | "sm0407-1-a08" | "sm0407-1-a09" => "044",
        _ => return Err(ApiError::state_conflict("04_038_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let guard_err = |msg: &str| ApiError::guard(format!("04_{api_no}_GUARD"), msg);
    let edge_code: String = if api_no == "044" {
        ["SM0407-1-A07", "SM0407-1-A08", "SM0407-1-A09"]
            .iter()
            .find(|c| find_transition(&SM0407_1, &row.3, c).is_some())
            .map(|s| s.to_string())
            .ok_or_else(|| state_err("当前状态无适用边"))?
    } else {
        act.to_ascii_uppercase()
    };
    let edge = find_transition(&SM0407_1, &row.3, &edge_code)
        .ok_or_else(|| state_err("当前状态无适用边"))?;
    let mut changes = json!({"state": edge.to});
    let mut progress: Option<BigDecimal> = None;
    match edge_code.as_str() {
        "SM0407-1-A01" => {
            let unready: i64 = sqlx::query_scalar(
                r#"
                SELECT COUNT(*) FROM pm_dependency d
                JOIN pm_task t ON t.id = d.depends_id
                WHERE d.task_id = $1 AND t.state <> 'done'
                "#,
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if unready > 0 {
                return Err(guard_err("前置依赖未完成，不可开始"));
            }
        }
        "SM0407-1-A02" => {
            let Some(owner_id) = input.owner_id else {
                return Err(ApiError::invalid_field("owner_id", "阻塞责任人必填"));
            };
            let Some(due_on) = input.due_on else {
                return Err(ApiError::invalid_field("due_on", "预计解除日期必填"));
            };
            if !employee_active(tx, owner_id).await? {
                return Err(ApiError::invalid_field("owner_id", "阻塞责任人无效"));
            }
            changes["block_owner_id"] = json!(owner_id);
            changes["block_due_on"] = json!(due_on.to_string());
            changes["reason"] = json!(input.reason.trim());
        }
        "SM0407-1-A03" => {
            changes["released_at"] = json!(ctx.now);
        }
        "SM0407-1-A04" => {
            changes["submitted_at"] = json!(ctx.now);
        }
        "SM0407-1-A05" => {
            let conclusion = input
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::invalid_field("conclusion", "验证结论必填"))?;
            require_text("conclusion", conclusion, 1, 1000)?;
            if employee_id == row.1 {
                return Err(guard_err("验收人不得为任务责任人本人"));
            }
            progress = Some(BigDecimal::from(1));
            sqlx::query("UPDATE pm_task SET finished_at = $2, progress = 1 WHERE id = $1")
                .bind(id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            changes["conclusion"] = json!(conclusion);
        }
        "SM0407-1-A06" => {
            if employee_id == row.1 {
                return Err(guard_err("退回验证须由验收人执行"));
            }
        }
        "SM0407-1-A07" | "SM0407-1-A08" | "SM0407-1-A09" => {
            let dependents_active: i64 = sqlx::query_scalar(
                r#"
                SELECT COUNT(*) FROM pm_dependency d
                JOIN pm_task t ON t.id = d.task_id
                WHERE d.depends_id = $1 AND t.state IN ('running', 'verifying')
                "#,
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if dependents_active > 0 {
                return Err(guard_err("存在正在执行的后续依赖任务，不可取消"));
            }
            changes["cancelled_at"] = json!(ctx.now);
        }
        _ => return Err(state_err("不支持的动作")),
    }
    let rv: i64 = if let Some(p) = progress {
        sqlx::query_scalar(
            "UPDATE pm_task SET state = $2, progress = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
        )
        .bind(id)
        .bind(edge.to)
        .bind(p)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        sqlx::query_scalar(
            "UPDATE pm_task SET state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
        )
        .bind(id)
        .bind(edge.to)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    };
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_task.{act}"),
        "pm_task",
        Some(id),
        Some(json!({"state": row.3})),
        Some(json!({"state": edge.to, "reason": input.reason.trim(), "facts": changes})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "task_status_changed",
        input.reason.trim(),
        Some(json!({"task_id": id, "from": row.3, "to": edge.to, "action_code": edge_code, "history_id": audit_id, "facts": changes})),
        false,
    )
    .await?;
    Ok(json!({
        "id": id,
        "state": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：项目变更（SM0411-1）
// ---------------------------------------------------------------------------

async fn apply_change_baseline(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    change_id: Uuid,
    project: &ProjectRow,
    change_request_no: &str,
) -> AppResult<Value> {
    let after_spec: Option<Value> =
        sqlx::query_scalar("SELECT after_spec FROM pm_change WHERE id = $1")
            .bind(change_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some(after_spec) = after_spec else {
        return Ok(json!({}));
    };
    let ends_on: Option<NaiveDate> = after_spec
        .get("ends_on")
        .and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    if let Some(ends_on) = ends_on
        && ends_on != project.plan_end
    {
        sqlx::query(
            "UPDATE pm_project SET plan_end = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(project.id)
        .bind(ends_on)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        return Ok(json!({"request_no": change_request_no, "plan_end": ends_on.to_string()}));
    }
    Ok(json!({"request_no": change_request_no, "plan_end": project.plan_end.to_string()}))
}

pub async fn transition_change(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, String, Option<Uuid>, BigDecimal, Option<Uuid>, i64)>(
        "SELECT project_id, request_no, status, requirement_id, delta, approval_id, row_version FROM pm_change WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.6)?;
    let project = load_project_plain(tx, row.0).await?;
    let api_no = match act.as_str() {
        "sm0411-1-a01" => "045",
        "sm0411-1-a02" => "046",
        "sm0411-1-a03" => "047",
        "sm0411-1-a04" => "048",
        "sm0411-1-a05" => "049",
        "sm0411-1-a07" => "050",
        _ => return Err(ApiError::state_conflict("04_045_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let edge =
        find_transition(&SM0411_1, &row.2, &act).ok_or_else(|| state_err("当前状态无适用边"))?;
    let target = approval_target(tx, &project, "pm_change", id, ctx.now).await?;
    let mut changes = json!({"status": edge.to});
    let mut approval_id = row.5;
    match act.as_str() {
        "sm0411-1-a01" => {
            // 发起审批 / 送审：携带审批单时一次性消费并登记；未携带进入 review 挂起待 B5 审批中心
            if let Some(aid) = input.approval_id {
                let consumed = consume_approval(
                    tx,
                    ctx,
                    Some(aid),
                    "pm_change",
                    id,
                    &act,
                    row.6,
                    &target,
                    "04_045_EVIDENCE",
                )
                .await?;
                approval_id = Some(consumed);
                sqlx::query("UPDATE pm_change SET approval_id = $2 WHERE id = $1")
                    .bind(id)
                    .bind(consumed)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                changes["approval_consumed"] = json!(true);
            } else {
                changes["approval_pending"] = json!("approval_center_b5");
            }
        }
        "sm0411-1-a02" => {
            if let Some(aid) = input.approval_id {
                let consumed = consume_approval(
                    tx,
                    ctx,
                    Some(aid),
                    "pm_change",
                    id,
                    &act,
                    row.6,
                    &target,
                    "04_046_EVIDENCE",
                )
                .await?;
                approval_id = Some(consumed);
                sqlx::query("UPDATE pm_change SET approval_id = $2 WHERE id = $1")
                    .bind(id)
                    .bind(consumed)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            }
        }
        "sm0411-1-a03" => {
            if let Some(aid) = input.approval_id {
                let consumed = consume_approval(
                    tx,
                    ctx,
                    Some(aid),
                    "pm_change",
                    id,
                    &act,
                    row.6,
                    &target,
                    "04_047_EVIDENCE",
                )
                .await?;
                approval_id = Some(consumed);
                sqlx::query("UPDATE pm_change SET approval_id = $2 WHERE id = $1")
                    .bind(id)
                    .bind(consumed)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            } else if row.5.is_none() {
                return Err(ApiError::state_conflict(
                    "04_047_EVIDENCE",
                    "内审未通过或缺少审批依据，不能请求客户确认",
                ));
            }
        }
        "sm0411-1-a04" => {
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_change",
                id,
                &act,
                row.6,
                &target,
                "04_048_EVIDENCE",
            )
            .await?;
            let applied = apply_change_baseline(tx, ctx, id, &project, &row.1).await?;
            changes["baseline"] = applied;
        }
        "sm0411-1-a05" => {
            let conclusion = input
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::invalid_field("conclusion", "确认结论必填"))?;
            require_text("conclusion", conclusion, 1, 1000)?;
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_change",
                id,
                &act,
                row.6,
                &target,
                "04_049_EVIDENCE",
            )
            .await?;
            if let Some(evidence) = input.evidence_ids.as_ref().and_then(|v| v.first())
                && hope_contract::service::file_ready(tx, *evidence).await?
            {
                sqlx::query("UPDATE pm_change SET client_proof_id = $2 WHERE id = $1")
                    .bind(id)
                    .bind(evidence)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            }
            if row.4 != 0 {
                changes["contract_change_pending"] = json!(true);
            }
            let applied = apply_change_baseline(tx, ctx, id, &project, &row.1).await?;
            changes["baseline"] = applied;
            changes["conclusion"] = json!(conclusion);
        }
        "sm0411-1-a07" => {
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_change",
                id,
                &act,
                row.6,
                &target,
                "04_050_EVIDENCE",
            )
            .await?;
            if row.4 != 0 {
                let linked: bool = sqlx::query_scalar(
                    "SELECT contract_change_id IS NOT NULL FROM pm_change WHERE id = $1",
                )
                .bind(id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                changes["contract_change_linked"] = json!(linked);
            }
        }
        _ => return Err(state_err("不支持的动作")),
    }
    let _ = approval_id;
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_change SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_change.{act}"),
        "pm_change",
        Some(id),
        Some(json!({"status": row.2})),
        Some(json!({"status": edge.to, "reason": input.reason.trim(), "facts": changes})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "change_status_changed",
        input.reason.trim(),
        Some(json!({"change_id": id, "request_no": row.1, "from": row.2, "to": edge.to, "action_code": act, "history_id": audit_id, "facts": changes})),
        matches!(edge.to, "customer" | "running" | "closed"),
    )
    .await?;
    Ok(json!({
        "id": id,
        "status": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：项目缺陷（SM0412-1）
// ---------------------------------------------------------------------------

pub async fn transition_defect(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let employee_id = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, String, i64)>(
        "SELECT project_id, owner_id, severity, status, row_version FROM pm_defect WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.4)?;
    let project = load_project_plain(tx, row.0).await?;
    let api_no = match act.as_str() {
        "sm0412-1-a01" | "sm0412-1-a02" => "051",
        "sm0412-1-a03" => "052",
        "sm0412-1-a04" | "sm0412-1-a05" => "053",
        _ => return Err(ApiError::state_conflict("04_051_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let guard_err = |msg: &str| ApiError::guard(format!("04_{api_no}_GUARD"), msg);
    // 修复接口（a01）同时承载 open→retest（A01）与 reopened→retest（A02）；重开接口（a04）承载 A04/A05
    let edge_code: String = if api_no == "051" {
        ["SM0412-1-A01", "SM0412-1-A02"]
            .iter()
            .find(|c| find_transition(&SM0412_1, &row.3, c).is_some())
            .map(|s| s.to_string())
            .ok_or_else(|| state_err("当前状态无适用边"))?
    } else if api_no == "053" {
        ["SM0412-1-A04", "SM0412-1-A05"]
            .iter()
            .find(|c| find_transition(&SM0412_1, &row.3, c).is_some())
            .map(|s| s.to_string())
            .ok_or_else(|| state_err("当前状态无适用边"))?
    } else {
        act.to_ascii_uppercase()
    };
    let edge = find_transition(&SM0412_1, &row.3, &edge_code)
        .ok_or_else(|| state_err("当前状态无适用边"))?;
    let evidence_ids = input.evidence_ids.clone().unwrap_or_default();
    let mut changes = json!({"status": edge.to, "severity": row.2});
    match edge_code.as_str() {
        "SM0412-1-A01" | "SM0412-1-A02" => {
            let Some(ready) = ready_evidence(tx, &evidence_ids).await? else {
                return Err(guard_err("修复须提交有效证据"));
            };
            sqlx::query("UPDATE pm_defect SET proof_id = $2 WHERE id = $1")
                .bind(id)
                .bind(ready)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            changes["proof_id"] = json!(ready);
        }
        "SM0412-1-A03" => {
            let conclusion = input
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::invalid_field("conclusion", "复测结论必填"))?;
            require_text("conclusion", conclusion, 1, 1000)?;
            if employee_id == row.1 {
                return Err(guard_err("复测人不得为缺陷责任人本人"));
            }
            changes["conclusion"] = json!(conclusion);
        }
        "SM0412-1-A04" | "SM0412-1-A05" => {
            changes["reopened_at"] = json!(ctx.now);
        }
        _ => return Err(state_err("不支持的动作")),
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_defect SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_defect.{act}"),
        "pm_defect",
        Some(id),
        Some(json!({"status": row.3})),
        Some(json!({"status": edge.to, "reason": input.reason.trim(), "facts": changes})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "defect_status_changed",
        input.reason.trim(),
        Some(json!({"defect_id": id, "from": row.3, "to": edge.to, "action_code": edge_code, "history_id": audit_id, "facts": changes})),
        false,
    )
    .await?;
    Ok(json!({
        "id": id,
        "status": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：项目上线批次（SM0413-1）
// ---------------------------------------------------------------------------

pub async fn transition_deployment(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    let row = sqlx::query_as::<_, (Uuid, String, String, String, i64)>(
        "SELECT project_id, result, checklist::text, rollback_plan, row_version FROM pm_deployment WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.4)?;
    let project = load_project_plain(tx, row.0).await?;
    let api_no = match act.as_str() {
        "sm0413-1-a01" => "054",
        "sm0413-1-a02" => "055",
        "sm0413-1-a03" => "056",
        "sm0413-1-a04" | "sm0413-1-a05" => "057",
        _ => return Err(ApiError::state_conflict("04_054_STATE", "未知动作编码")),
    };
    let state_err = |msg: &str| ApiError::state_conflict(format!("04_{api_no}_STATE"), msg);
    let guard_err = |msg: &str| ApiError::guard(format!("04_{api_no}_GUARD"), msg);
    let edge_code: String = if api_no == "057" {
        ["SM0413-1-A04", "SM0413-1-A05"]
            .iter()
            .find(|c| find_transition(&SM0413_1, &row.1, c).is_some())
            .map(|s| s.to_string())
            .ok_or_else(|| state_err("当前状态无适用边"))?
    } else {
        act.to_ascii_uppercase()
    };
    let edge = find_transition(&SM0413_1, &row.1, &edge_code)
        .ok_or_else(|| state_err("当前状态无适用边"))?;
    let target = approval_target(tx, &project, "pm_deployment", id, ctx.now).await?;
    let evidence_ids = input.evidence_ids.clone().unwrap_or_default();
    let mut changes = json!({"result": edge.to});
    match edge_code.as_str() {
        "SM0413-1-A01" => {
            consume_approval(
                tx,
                ctx,
                input.approval_id,
                "pm_deployment",
                id,
                &act,
                row.4,
                &target,
                "04_054_EVIDENCE",
            )
            .await?;
            let checklist: Value = serde_json::from_str(&row.2).unwrap_or_else(|_| json!([]));
            let all_passed = checklist.as_array().is_some_and(|a| {
                !a.is_empty()
                    && a.iter()
                        .all(|i| i.get("passed").and_then(Value::as_bool) == Some(true))
            });
            if !all_passed || row.3.trim().is_empty() {
                return Err(guard_err("审批备份或核对清单不齐备"));
            }
            if blocking_defects_open(tx, project.id).await?
                || blocking_risks_open(tx, project.id).await?
            {
                return Err(guard_err("存在未关闭的阻断缺陷或阻断风险，禁止部署"));
            }
            sqlx::query("UPDATE pm_deployment SET actual_at = $2 WHERE id = $1")
                .bind(id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            changes["actual_at"] = json!(ctx.now);
        }
        "SM0413-1-A02" => {
            let conclusion = input
                .conclusion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::invalid_field("conclusion", "验证结论必填"))?;
            require_text("conclusion", conclusion, 1, 1000)?;
            let Some(ready) = ready_evidence(tx, &evidence_ids).await? else {
                return Err(guard_err("上线证据不齐全"));
            };
            sqlx::query("UPDATE pm_deployment SET proof_id = $2 WHERE id = $1")
                .bind(id)
                .bind(ready)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            changes["proof_id"] = json!(ready);
            changes["conclusion"] = json!(conclusion);
            // 先落成功状态，供上线节点触发条件读取（最终 UPDATE 幂等覆盖同一值）
            sqlx::query("UPDATE pm_deployment SET result = 'success' WHERE id = $1")
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            let node_facts = json!({
                "project_id": project.id,
                "contract_id": project.contract_id,
                "deployment_id": id,
                "proof_id": ready,
                "conclusion": conclusion
            });
            write_node_fact_for_contract(
                tx,
                ctx,
                project.contract_id,
                &format!("pm_node:deployment:{id}:success"),
                "launch",
                node_facts,
            )
            .await?;
            let extra = json!({"project_id": project.id, "deployment_id": id});
            let triggered = evaluate_contract_triggers(
                tx,
                ctx,
                project.contract_id,
                TriggerMatcher::Launch,
                "pm_deployment",
                &extra,
            )
            .await?;
            if !triggered.is_empty() {
                changes["installments_triggered"] = json!(triggered);
            }
        }
        "SM0413-1-A03" => {
            changes["failed_reason"] = json!(input.reason.trim());
        }
        "SM0413-1-A04" | "SM0413-1-A05" => {
            if edge_code == "SM0413-1-A05" {
                let extra = json!({"project_id": project.id, "deployment_id": id});
                let adjusted = adjust_contract_triggers(
                    tx,
                    ctx,
                    project.contract_id,
                    TriggerMatcher::Launch,
                    &format!("d:{}:r", id.simple()),
                    &extra,
                )
                .await?;
                if !adjusted.is_empty() {
                    changes["installments_adjusted"] = json!(adjusted);
                }
            }
            changes["rolled_back_at"] = json!(ctx.now);
        }
        _ => return Err(state_err("不支持的动作")),
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_deployment SET result = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_deployment.{act}"),
        "pm_deployment",
        Some(id),
        Some(json!({"result": row.1})),
        Some(json!({"result": edge.to, "reason": input.reason.trim(), "facts": changes})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "deployment_status_changed",
        input.reason.trim(),
        Some(json!({"deployment_id": id, "from": row.1, "to": edge.to, "action_code": edge_code, "history_id": audit_id, "facts": changes})),
        matches!(edge.to, "success" | "rolled_back"),
    )
    .await?;
    Ok(json!({
        "id": id,
        "result": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// 人工流转：验收轮次撤销（SM0415-1-A03）
// ---------------------------------------------------------------------------

pub async fn transition_acceptance(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    require_text("reason", &input.reason, 1, 500)?;
    if act != "sm0415-1-a03" {
        return Err(ApiError::state_conflict("04_058_STATE", "未知动作编码"));
    }
    let row = sqlx::query_as::<_, (Uuid, Option<Uuid>, String, String, i64)>(
        "SELECT project_id, milestone_id, request_no, conclusion, row_version FROM pm_acceptance WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.4)?;
    let project = load_project_plain(tx, row.0).await?;
    let edge = find_transition(&SM0415_1, &row.3, &act)
        .ok_or_else(|| ApiError::state_conflict("04_058_STATE", "当前状态无适用边"))?;
    let target = approval_target(tx, &project, "pm_acceptance", id, ctx.now).await?;
    consume_approval(
        tx,
        ctx,
        input.approval_id,
        "pm_acceptance",
        id,
        &act,
        row.4,
        &target,
        "04_058_EVIDENCE",
    )
    .await?;
    let rv: i64 = sqlx::query_scalar(
        "UPDATE pm_acceptance SET conclusion = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 留存原结论事件与撤销记录；已入账节点发起调整事实（不删除原触发事实）
    let extra = json!({
        "project_id": project.id,
        "acceptance_id": id,
        "milestone_id": row.1,
        "request_no": row.2
    });
    let adjusted = adjust_contract_triggers(
        tx,
        ctx,
        project.contract_id,
        TriggerMatcher::Acceptance,
        &format!("a:{}:r", id.simple()),
        &extra,
    )
    .await?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_acceptance.{act}"),
        "pm_acceptance",
        Some(id),
        Some(json!({"conclusion": row.3})),
        Some(json!({"conclusion": edge.to, "reason": input.reason.trim(), "installments_adjusted": adjusted})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "acceptance_revoked",
        input.reason.trim(),
        Some(json!({"acceptance_id": id, "from": row.3, "to": edge.to, "action_code": act, "history_id": audit_id, "installments_adjusted": adjusted})),
        true,
    )
    .await?;
    Ok(json!({
        "id": id,
        "conclusion": edge.to,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

/// 客户在线验收通过后写触发事实（供 portal 模块调用）。
pub(crate) async fn on_acceptance_passed(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project: &ProjectRow,
    acceptance_id: Uuid,
    milestone_id: Option<Uuid>,
) -> AppResult<()> {
    let node_facts = json!({
        "project_id": project.id,
        "contract_id": project.contract_id,
        "acceptance_id": acceptance_id,
        "milestone_id": milestone_id
    });
    write_node_fact_for_contract(
        tx,
        ctx,
        project.contract_id,
        &format!("pm_node:acceptance:{acceptance_id}:passed"),
        "acceptance",
        node_facts,
    )
    .await?;
    let extra = json!({
        "project_id": project.id,
        "acceptance_id": acceptance_id,
        "milestone_id": milestone_id
    });
    evaluate_contract_triggers(
        tx,
        ctx,
        project.contract_id,
        TriggerMatcher::Acceptance,
        "pm_acceptance",
        &extra,
    )
    .await?;
    Ok(())
}

pub(crate) fn due_or_fallback_due(due_on: NaiveDate, now: DateTime<Utc>) -> NaiveDate {
    let today = today_beijing(now);
    if due_on >= today {
        due_on
    } else {
        today + Duration::days(3)
    }
}

// ---------------------------------------------------------------------------
// S2 最小补丁：风险误录解除（SM0410-1 A02/A03，P0-3 A 第 1 组）
// ---------------------------------------------------------------------------

pub async fn transition_risk(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: &ActionReq,
) -> AppResult<Value> {
    let employee_id = staff_employee(ctx).await?;
    let act = action_code.to_ascii_lowercase();
    if !matches!(act.as_str(), "sm0410-1-a02" | "sm0410-1-a03") {
        return Err(ApiError::state_conflict("04_006_STATE", "未知动作编码"));
    }
    require_text("reason", &input.reason, 1, 1000)?;
    let row = sqlx::query_as::<_, (Uuid, Uuid, String, NaiveDate, Option<DateTime<Utc>>, i64)>(
        "SELECT project_id, owner_id, severity, due_on, closed_at, row_version FROM pm_risk WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.5)?;
    if row.4.is_some() {
        return Err(ApiError::state_conflict(
            "04_006_STATE",
            "风险已解除，不可重复解除",
        ));
    }
    let project = load_project_plain(tx, row.0).await?;
    if matches!(project.status.as_str(), "archived" | "ended") {
        return Err(ApiError::guard("04_006_GUARD", "项目已归档或终止"));
    }
    if employee_id != row.1
        && employee_id != project.manager_id
        && !is_project_supervisor(tx, employee_id, project.manager_id, ctx.now).await?
    {
        return Err(ApiError::forbidden(
            "仅风险责任人、项目经理或交付主管可解除风险",
        ));
    }
    let from = if row.3 < today_beijing(ctx.now) {
        "overdue"
    } else {
        "open"
    };
    let reason = input.reason.trim();
    let rv: i64 = sqlx::query_scalar(
        r#"
        UPDATE pm_risk
        SET closed_at = $2, closed_by = $3, resolution_note = $4, updated_at = $2,
            row_version = row_version + 1
        WHERE id = $1
        RETURNING row_version
        "#,
    )
    .bind(id)
    .bind(ctx.now)
    .bind(employee_id)
    .bind(reason)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project.id, ctx.now).await?;
    let audit_id = write_audit_redacted(
        tx,
        ctx,
        &format!("pm_risk.{act}"),
        "pm_risk",
        Some(id),
        Some(json!({"closed_at": null, "row_version": row.5})),
        Some(json!({
            "closed_at": ctx.now,
            "closed_by": employee_id,
            "resolution_note": reason,
            "from": from,
            "to": "closed",
            "action_code": act,
            "severity": row.2,
            "owner_id": row.1
        })),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project.id,
        "risk_closed",
        reason,
        Some(json!({
            "risk_id": id,
            "from": from,
            "to": "closed",
            "action_code": act,
            "severity": row.2,
            "owner_id": row.1,
            "closed_by": employee_id,
            "resolution_note": reason,
            "history_id": audit_id
        })),
        false,
    )
    .await?;
    Ok(json!({
        "id": id,
        "status": "closed",
        "closed_at": ctx.now,
        "closed_by": employee_id,
        "resolution_note": reason,
        "row_version": rv,
        "action_code": act,
        "history_id": audit_id
    }))
}

// ---------------------------------------------------------------------------
// S2 最小补丁：项目成员与客户披露 scope 维护（增/改/删）
// 鉴权沿用既有 ScopeSpec 规则口径：pm_project/member（self_and_collab），
// 服务端再限项目经理或交付主管；员工成员 rights 由服务端模板生成，客户披露只允许四个受控 scope。
// ---------------------------------------------------------------------------

const MEMBER_SCOPES: &[&str] = &["progress", "deliveries", "acceptance", "change"];

#[derive(Debug, Clone, FromRow)]
struct MemberRow {
    employee_id: Option<Uuid>,
    member_id: Option<Uuid>,
    role: String,
    rights: Value,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    row_version: i64,
}

#[derive(Debug, Clone, FromRow)]
struct MemberViewRow {
    id: Uuid,
    project_id: Uuid,
    employee_id: Option<Uuid>,
    member_id: Option<Uuid>,
    role: String,
    rights: Value,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    row_version: i64,
    employee_name: Option<String>,
    member_name: Option<String>,
}

fn member_view(row: MemberViewRow) -> Value {
    let scopes = json!({
        "progress": crate::portal::scope_permits(&row.rights, "progress"),
        "deliveries": crate::portal::scope_permits(&row.rights, "deliveries"),
        "acceptance": crate::portal::scope_permits(&row.rights, "acceptance"),
        "change": crate::portal::scope_permits(&row.rights, "change"),
    });
    json!({
        "id": row.id,
        "project_id": row.project_id,
        "employee_id": row.employee_id,
        "member_id": row.member_id,
        "role": row.role,
        "rights": row.rights,
        "scopes": scopes,
        "starts_at": row.starts_at,
        "ends_at": row.ends_at,
        "row_version": row.row_version,
        "employee_name": row.employee_name,
        "member_name": row.member_name
    })
}

fn canonical_scopes(raw: &[String]) -> AppResult<Vec<String>> {
    let mut picked: Vec<String> = Vec::new();
    for item in raw {
        let s = item.trim().to_ascii_lowercase();
        if s == "all" || s == "*" {
            return Err(ApiError::invalid_field(
                "scopes",
                "客户披露范围不允许 all/*，须逐项授予 progress/deliveries/acceptance/change",
            ));
        }
        if !MEMBER_SCOPES.contains(&s.as_str()) {
            return Err(ApiError::invalid_field(
                "scopes",
                "未知披露范围，仅支持 progress/deliveries/acceptance/change",
            ));
        }
        if !picked.contains(&s) {
            picked.push(s);
        }
    }
    Ok(MEMBER_SCOPES
        .iter()
        .filter(|m| picked.iter().any(|p| p == **m))
        .map(|s| s.to_string())
        .collect())
}

fn parse_member_scopes(
    scopes: Option<&Vec<String>>,
    booleans: [Option<bool>; 4],
) -> AppResult<Option<Vec<String>>> {
    let any_bool = booleans.iter().any(Option::is_some);
    match (scopes, any_bool) {
        (Some(_), true) => Err(ApiError::invalid_field(
            "scopes",
            "请仅使用 scopes 数组或四个布尔开关之一，不可同时提交",
        )),
        (Some(list), false) => Ok(Some(canonical_scopes(list)?)),
        (None, true) => {
            let picked: Vec<String> = MEMBER_SCOPES
                .iter()
                .zip(booleans.iter())
                .filter(|(_, b)| **b == Some(true))
                .map(|(name, _)| name.to_string())
                .collect();
            Ok(Some(picked))
        }
        (None, false) => Ok(None),
    }
}

async fn load_member_view(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> AppResult<MemberViewRow> {
    let sql = r#"
        SELECT m.id, m.project_id, m.employee_id, m.member_id, m.role,
               COALESCE(m.rights, '{}'::jsonb) AS rights, m.starts_at, m.ends_at, m.row_version,
               (SELECT e.name FROM org_employee e WHERE e.id = m.employee_id) AS employee_name,
               (SELECT COALESCE(mem.display_name, a.login)
                  FROM iam_member mem JOIN iam_account a ON a.id = mem.account_id
                 WHERE mem.id = m.member_id) AS member_name
        FROM pm_member m WHERE m.id = $1
    "#;
    sqlx::query_as::<_, MemberViewRow>(sql)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)
}

async fn member_role(raw: Option<&str>, default: &str) -> AppResult<String> {
    let role = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default);
    require_text("role", role, 1, 32)?;
    Ok(role.to_string())
}

async fn require_member_maintainer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project: &ProjectRow,
) -> AppResult<Uuid> {
    let employee_id = staff_employee(ctx).await?;
    if employee_id != project.manager_id
        && !is_project_supervisor(tx, employee_id, project.manager_id, ctx.now).await?
    {
        return Err(ApiError::forbidden(
            "仅项目经理或交付主管可维护项目成员与披露范围",
        ));
    }
    Ok(employee_id)
}

pub async fn create_member(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    if_match: Option<&str>,
    input: &CreateMember,
) -> AppResult<Value> {
    let project = load_project_for_update(tx, project_id).await?;
    check_if_match(true, if_match, project.row_version)?;
    require_member_maintainer(tx, ctx, &project).await?;
    match (input.employee_id, input.member_id) {
        (Some(_), Some(_)) => Err(ApiError::invalid_field(
            "employee_id",
            "员工成员与客户披露成员须二选一",
        )),
        (None, None) => Err(ApiError::invalid_field(
            "employee_id",
            "须提供 employee_id（员工成员）或 member_id（客户披露成员）",
        )),
        (Some(emp), None) => {
            if parse_member_scopes(
                input.scopes.as_ref(),
                [
                    input.progress,
                    input.deliveries,
                    input.acceptance,
                    input.change,
                ],
            )?
            .is_some()
            {
                return Err(ApiError::invalid_field(
                    "scopes",
                    "员工成员 rights 由服务端模板生成，不可手工设置披露范围",
                ));
            }
            if !employee_active(tx, emp).await? {
                return Err(ApiError::state_conflict(
                    "04_061_EMPLOYEE",
                    "员工不存在或已离职",
                ));
            }
            let role = member_role(input.role.as_deref(), "member").await?;
            let dup: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM pm_member
                    WHERE project_id = $1 AND employee_id = $2
                      AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
                )
                "#,
            )
            .bind(project_id)
            .bind(emp)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if dup {
                return Err(ApiError::conflict(
                    "04_061_DUPLICATE",
                    "该员工已是项目有效成员",
                ));
            }
            let starts_at = input.starts_at.unwrap_or(ctx.now);
            if let Some(ends_at) = input.ends_at
                && ends_at <= starts_at
            {
                return Err(ApiError::invalid_field("ends_at", "有效期结束须晚于开始"));
            }
            let rights = json!({"scopes": ["all"], "source": "manual"});
            let row_id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO pm_member
                    (project_id, employee_id, member_id, role, rights, starts_at, ends_at, created_at, updated_at)
                VALUES ($1, $2, NULL, $3, $4, $5, $6, $7, $7)
                RETURNING id
                "#,
            )
            .bind(project_id)
            .bind(emp)
            .bind(&role)
            .bind(&rights)
            .bind(starts_at)
            .bind(input.ends_at)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            bump_project(tx, project_id, ctx.now).await?;
            let view = member_view(load_member_view(tx, row_id).await?);
            write_audit_redacted(
                tx,
                ctx,
                "pm_project.member",
                "pm_member",
                Some(row_id),
                None,
                Some(view.clone()),
                project.entity_id,
                Some(project.customer_id),
            )
            .await?;
            write_pm_event(
                tx,
                ctx,
                project_id,
                "member_added",
                &format!("添加项目员工成员（角色：{role}）"),
                Some(json!({"member_row_id": row_id, "employee_id": emp, "role": role, "starts_at": starts_at, "ends_at": input.ends_at})),
                false,
            )
            .await?;
            Ok(view)
        }
        (None, Some(member)) => {
            let info: Option<(Uuid, String, Option<DateTime<Utc>>)> =
                sqlx::query_as("SELECT customer_id, state, ends_at FROM iam_member WHERE id = $1")
                    .bind(member)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            let Some((customer_id, state, member_ends)) = info else {
                return Err(ApiError::invalid_field("member_id", "客户成员不存在"));
            };
            if customer_id != project.customer_id {
                return Err(ApiError::forbidden("客户成员不属于该项目客户"));
            }
            if state != "active" || member_ends.is_some_and(|e| e <= ctx.now) {
                return Err(ApiError::state_conflict(
                    "04_061_MEMBER",
                    "客户成员未启用或已失效",
                ));
            }
            let role = member_role(input.role.as_deref(), "client").await?;
            let scopes = parse_member_scopes(
                input.scopes.as_ref(),
                [
                    input.progress,
                    input.deliveries,
                    input.acceptance,
                    input.change,
                ],
            )?
            .unwrap_or_default();
            let dup: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM pm_member
                    WHERE project_id = $1 AND member_id = $2
                      AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3)
                )
                "#,
            )
            .bind(project_id)
            .bind(member)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if dup {
                return Err(ApiError::conflict(
                    "04_061_DUPLICATE",
                    "该客户成员已在此项目披露名单中",
                ));
            }
            let starts_at = input.starts_at.unwrap_or(ctx.now);
            if let Some(ends_at) = input.ends_at
                && ends_at <= starts_at
            {
                return Err(ApiError::invalid_field("ends_at", "有效期结束须晚于开始"));
            }
            let rights = json!({"scopes": scopes});
            let row_id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO pm_member
                    (project_id, employee_id, member_id, role, rights, starts_at, ends_at, created_at, updated_at)
                VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, $7)
                RETURNING id
                "#,
            )
            .bind(project_id)
            .bind(member)
            .bind(&role)
            .bind(&rights)
            .bind(starts_at)
            .bind(input.ends_at)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            bump_project(tx, project_id, ctx.now).await?;
            let view = member_view(load_member_view(tx, row_id).await?);
            write_audit_redacted(
                tx,
                ctx,
                "pm_project.member",
                "pm_member",
                Some(row_id),
                None,
                Some(view.clone()),
                project.entity_id,
                Some(project.customer_id),
            )
            .await?;
            write_pm_event(
                tx,
                ctx,
                project_id,
                "member_added",
                &format!("添加客户披露成员（角色：{role}）"),
                Some(json!({"member_row_id": row_id, "member_id": member, "role": role, "scopes": scopes, "starts_at": starts_at, "ends_at": input.ends_at})),
                false,
            )
            .await?;
            Ok(view)
        }
    }
}

pub async fn update_member(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    member_row_id: Uuid,
    if_match: Option<&str>,
    input: &UpdateMember,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    require_member_maintainer(tx, ctx, &project).await?;
    let row = sqlx::query_as::<_, MemberRow>(
        r#"
        SELECT employee_id, member_id, role,
               COALESCE(rights, '{}'::jsonb) AS rights, starts_at, ends_at, row_version
        FROM pm_member WHERE id = $1 AND project_id = $2 FOR UPDATE
        "#,
    )
    .bind(member_row_id)
    .bind(project_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.row_version)?;
    let mut new_role = row.role.clone();
    let mut new_rights = row.rights.clone();
    let mut new_ends_at = row.ends_at;
    let mut changed = false;
    if let Some(role) = input.role.as_deref() {
        let role = member_role(Some(role), &row.role).await?;
        if role != new_role {
            new_role = role;
            changed = true;
        }
    }
    if let Some(scopes) = parse_member_scopes(
        input.scopes.as_ref(),
        [
            input.progress,
            input.deliveries,
            input.acceptance,
            input.change,
        ],
    )? {
        if row.member_id.is_none() {
            return Err(ApiError::invalid_field(
                "scopes",
                "员工成员 rights 由服务端模板生成，不可手工设置披露范围",
            ));
        }
        let rights = json!({"scopes": scopes});
        if rights != new_rights {
            new_rights = rights;
            changed = true;
        }
    }
    if let Some(ends_at) = input.ends_at
        && ends_at <= row.starts_at
    {
        return Err(ApiError::invalid_field("ends_at", "有效期结束须晚于开始"));
    }
    if let Some(ends_at) = input.ends_at
        && Some(ends_at) != new_ends_at
    {
        new_ends_at = Some(ends_at);
        changed = true;
    }
    if !changed {
        return Err(ApiError::state_conflict("04_061_EMPTY", "无更新字段"));
    }
    let rv: i64 = sqlx::query_scalar(
        r#"
        UPDATE pm_member
        SET role = $2, rights = $3, ends_at = $4, updated_at = $5, row_version = row_version + 1
        WHERE id = $1
        RETURNING row_version
        "#,
    )
    .bind(member_row_id)
    .bind(&new_role)
    .bind(&new_rights)
    .bind(new_ends_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    let view = member_view(load_member_view(tx, member_row_id).await?);
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.member.update",
        "pm_member",
        Some(member_row_id),
        Some(json!({"role": row.role, "rights": row.rights, "ends_at": row.ends_at, "row_version": row.row_version})),
        Some(json!({"role": new_role, "rights": new_rights, "ends_at": new_ends_at, "row_version": rv})),
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "member_updated",
        "更新项目成员/披露范围",
        Some(json!({"member_row_id": member_row_id, "role": new_role, "rights": new_rights, "ends_at": new_ends_at})),
        false,
    )
    .await?;
    Ok(view)
}

pub async fn remove_member(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    project_id: Uuid,
    member_row_id: Uuid,
    if_match: Option<&str>,
) -> AppResult<Value> {
    let _employee = staff_employee(ctx).await?;
    let project = load_project_for_update(tx, project_id).await?;
    require_member_maintainer(tx, ctx, &project).await?;
    let row = sqlx::query_as::<_, MemberRow>(
        r#"
        SELECT employee_id, member_id, role,
               COALESCE(rights, '{}'::jsonb) AS rights, starts_at, ends_at, row_version
        FROM pm_member WHERE id = $1 AND project_id = $2 FOR UPDATE
        "#,
    )
    .bind(member_row_id)
    .bind(project_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.row_version)?;
    sqlx::query("DELETE FROM pm_member WHERE id = $1")
        .bind(member_row_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    bump_project(tx, project_id, ctx.now).await?;
    write_audit_redacted(
        tx,
        ctx,
        "pm_project.member.remove",
        "pm_member",
        Some(member_row_id),
        Some(json!({"project_id": project_id, "employee_id": row.employee_id, "member_id": row.member_id, "role": row.role, "rights": row.rights, "starts_at": row.starts_at, "ends_at": row.ends_at, "row_version": row.row_version})),
        None,
        project.entity_id,
        Some(project.customer_id),
    )
    .await?;
    write_pm_event(
        tx,
        ctx,
        project_id,
        "member_removed",
        "移除项目成员/撤回客户披露",
        Some(json!({"member_row_id": member_row_id, "employee_id": row.employee_id, "member_id": row.member_id, "role": row.role})),
        false,
    )
    .await?;
    Ok(json!({"id": member_row_id, "deleted": true, "project_id": project_id}))
}
