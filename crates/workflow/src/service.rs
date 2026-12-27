//! 模块 10 审批中心领域服务（S1：模板/版本/模拟/发布/预览/提交/决定/转交加签/委托/撤回/补正/执行/提醒）。

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal};
use hope_iam::WriteCtx;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::defs;

type FinalizeRow = (String, Uuid, i64, String, Value, String, String, Uuid);
type WfNode = (Uuid, String, String, Option<String>, Value);
type WfNodeRow = (Uuid, String, String, Option<String>, Option<Value>);
type ExecutionInstRow = (
    String,
    Uuid,
    i64,
    String,
    Value,
    String,
    Option<Uuid>,
    Option<DateTime<Utc>>,
    String,
    Option<DateTime<Utc>>,
);
type DelegationRow = (DateTime<Utc>, DateTime<Utc>, Option<DateTime<Utc>>, Value);
type DelegationRecordRow = (
    Uuid,
    Uuid,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    i64,
);
type SupplementRow = (Uuid, String, Uuid, String, Uuid, i64, String, Value, i64);
type ListByObjectRow = (
    Uuid,
    String,
    String,
    String,
    i64,
    Uuid,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    DateTime<Utc>,
    i64,
);

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTemplateReq {
    pub code: String,
    pub name: String,
    pub resource: String,
    pub action: String,
    pub owner_id: Uuid,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NodeReq {
    pub code: String,
    pub kind: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub assignees: Value,
    #[serde(default)]
    pub field_modes: Option<Value>,
    #[serde(default)]
    pub timeout_minutes: Option<i64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeReq {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub condition: Option<Value>,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateVersionReq {
    pub priority: i32,
    pub criteria: Value,
    pub form_spec: Value,
    pub nodes: Vec<NodeReq>,
    pub edges: Vec<EdgeReq>,
    pub starts_at: DateTime<Utc>,
    #[serde(default)]
    pub ends_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SimulateReq {
    pub sample: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublishReq {
    pub simulation_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewReq {
    pub resource: String,
    pub object_id: Uuid,
    pub action: String,
    pub source_version: i64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitReq {
    pub resource: String,
    pub object_id: Uuid,
    pub action: String,
    pub source_version: i64,
    pub form: Value,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    pub prior_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecideReq {
    pub decision: String,
    #[serde(default)]
    pub opinion: Option<String>,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteReq {
    pub mode: String,
    pub employee_id: Uuid,
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DelegationReq {
    pub to_id: Uuid,
    pub scope: Value,
    #[serde(default)]
    pub max_amount: Option<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReasonReq {
    pub reason: String,
    #[serde(default)]
    pub evidence_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SupplementReq {
    pub form: Value,
    #[serde(default)]
    pub file_ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyReq {
    pub evidence_id: Uuid,
    #[serde(default)]
    pub business_ref: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetryReq {
    pub reason: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RemindReq {
    /// 正式契约 API-10-050 字段 `reason`（选填 ≤300）；`message` 仅作兼容别名保留。
    #[serde(default, alias = "message")]
    pub reason: Option<String>,
}

pub fn err(status: u16, code: &str, msg: &str) -> ApiError {
    ApiError::new(status, code, msg)
}

fn stale_version(current: i64) -> ApiError {
    ApiError::stale_version().with_details(json!({"current_row_version": current}))
}

fn require_version(expected: i64, actual: i64) -> AppResult<()> {
    if expected != actual {
        return Err(stale_version(actual));
    }
    Ok(())
}

pub fn require_text(field: &str, v: &str, min: usize, max: usize) -> AppResult<()> {
    let n = v.chars().count();
    if n < min || n > max {
        return Err(ApiError::invalid_field(
            field,
            format!("长度须在 {min}～{max} 个字符之间"),
        ));
    }
    Ok(())
}

fn canonical_resource_action(
    resource: &str,
    action: &str,
) -> AppResult<(&'static str, &'static str)> {
    let spec = hope_iam::binding::spec_for(resource, action).ok_or_else(|| {
        err(
            422,
            "10_006_ACTION_NOT_REGISTERED",
            "该业务动作未在审批绑定白名单登记",
        )
    })?;
    Ok((spec.binding_resource, spec.binding_action))
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
) -> AppResult<Uuid> {
    hope_iam::write_audit(tx, ctx, action, object_type, object_id, before, after).await
}

struct ActionLinks {
    task_id: Option<Uuid>,
    next_employee_id: Option<Uuid>,
}

async fn insert_action(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    instance_id: Uuid,
    links: ActionLinks,
    action: &str,
    opinion: Option<&str>,
    changed: Value,
) -> AppResult<Uuid> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_action (instance_id, task_id, actor_id, request_key, action, opinion, changed_fields, next_employee_id, happened_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9,$9) RETURNING id",
    )
    .bind(instance_id)
    .bind(links.task_id)
    .bind(ctx.principal.account_id)
    .bind(ctx.trace_key)
    .bind(action)
    .bind(opinion)
    .bind(changed)
    .bind(links.next_employee_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(id)
}

async fn employee_account(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar(
        "SELECT id FROM iam_account WHERE employee_id = $1 AND state = 'active' LIMIT 1",
    )
    .bind(employee_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
    .map(|v| v.flatten())
}

async fn employee_of_account(
    tx: &mut Transaction<'_, Postgres>,
    account_id: Uuid,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar("SELECT employee_id FROM iam_account WHERE id = $1")
        .bind(account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)
        .map(|v| v.flatten())
}

async fn employee_active(tx: &mut Transaction<'_, Postgres>, employee_id: Uuid) -> AppResult<bool> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
        .bind(employee_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(matches!(
        state.as_deref(),
        Some("active") | Some("probation") | Some("regular")
    ))
}

async fn dept_of_employee(
    tx: &mut Transaction<'_, Postgres>,
    employee_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Option<Uuid>> {
    sqlx::query_scalar(
        "SELECT dept_id FROM org_assignment WHERE employee_id = $1 AND (ends_at IS NULL OR ends_at > $2) ORDER BY primary_job DESC, starts_at DESC LIMIT 1",
    )
    .bind(employee_id)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)
    .map(|v| v.flatten())
}

async fn business_row_version(
    tx: &mut Transaction<'_, Postgres>,
    resource: &str,
    object_id: Uuid,
) -> AppResult<Option<i64>> {
    let table = match resource {
        "ct_version" | "ct_change" | "ct_contract" | "svc_charge" | "svc_ticket" | "fin_period"
        | "fin_adjustment" | "fin_refund" | "fin_allocation" | "fin_bill_request"
        | "fin_statement" | "crm_quote" | "pm_project" | "pm_milestone" | "pm_requirement"
        | "pm_change" | "pm_deployment" | "pm_acceptance" | "sys_setting" | "kb_revision"
        | "ai_version" | "ai_operation" | "ai_egress" => resource,
        _ => return Ok(None),
    };
    let sql = format!("SELECT row_version FROM {table} WHERE id = $1");
    sqlx::query_scalar(&sql)
        .bind(object_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)
}

/// API-10-001 创建审批模板
pub async fn create_template(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &CreateTemplateReq,
) -> AppResult<Value> {
    require_text("code", &req.code, 1, 48)?;
    require_text("name", &req.name, 1, 120)?;
    require_text("resource", &req.resource, 1, 64)?;
    require_text("action", &req.action, 1, 48)?;
    let (resource, action) = canonical_resource_action(&req.resource, &req.action)
        .map_err(|e| err(422, "10_001_ACTION_NOT_REGISTERED", &e.message))?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_template (code, name, resource, action, owner_id, active, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,true,$6,$6) RETURNING id",
    )
    .bind(req.code.trim())
    .bind(req.name.trim())
    .bind(resource)
    .bind(action)
    .bind(req.owner_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| {
        if e.to_string().contains("uq_wf_template_01") {
            err(409, "KEY_CONFLICT", "模板编号已存在")
        } else {
            ApiError::internal(e)
        }
    })?;
    let history_id = audit(
        tx,
        ctx,
        "wf_template.create",
        "wf_template",
        Some(id),
        None,
        Some(json!({"code": req.code, "resource": resource, "action": action})),
    )
    .await?;
    Ok(json!({"template_id": id, "id": id, "row_version": 1, "history_id": history_id}))
}

/// API-10-002 编制流程版本（保存节点/连线并校验图结构）
pub async fn create_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    template_id: Uuid,
    req: &CreateVersionReq,
    expected: i64,
) -> AppResult<Value> {
    let template = sqlx::query_as::<_, (String, String, bool, i64)>(
        "SELECT resource, action, active, row_version FROM wf_template WHERE id = $1 FOR UPDATE",
    )
    .bind(template_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    require_version(expected, template.3)?;
    if req.starts_at >= req.ends_at.unwrap_or(DateTime::<Utc>::MAX_UTC) {
        return Err(ApiError::invalid_field("ends_at", "截止时间须晚于生效时间"));
    }
    validate_graph(&req.nodes, &req.edges)?;
    let declared_fields = form_field_codes(&req.form_spec);
    for n in &req.nodes {
        validate_node_extensions(n, &declared_fields)?;
    }
    let revision: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM wf_version WHERE template_id = $1",
    )
    .bind(template_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let version_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_version (template_id, revision, state, priority, criteria, form_spec, owner_id, starts_at, ends_at, created_at, updated_at) VALUES ($1,$2,'draft',$3,$4,$5,$6,$7,$8,$9,$9) RETURNING id",
    )
    .bind(template_id)
    .bind(revision)
    .bind(req.priority)
    .bind(&req.criteria)
    .bind(&req.form_spec)
    .bind(ctx.principal.employee_id.ok_or_else(|| ApiError::forbidden("缺少有效员工任职"))?)
    .bind(req.starts_at)
    .bind(req.ends_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut node_ids = std::collections::HashMap::new();
    for n in &req.nodes {
        let kind = n.kind.as_str();
        if !matches!(
            kind,
            "start" | "end" | "approve" | "condition" | "parallel" | "join" | "handle" | "cc"
        ) {
            return Err(err(422, "10_002_GRAPH_INVALID", "节点类型非法"));
        }
        let vote_mode = n.mode.as_deref();
        let minutes = n.timeout_minutes.unwrap_or(1440).max(1);
        let days = format!("{:.6}", minutes as f64 / 1440.0);
        let node_name = n
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(n.code.trim());
        let field_modes = n
            .field_modes
            .as_ref()
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| json!({}));
        let assignee_spec = if n.assignees.is_null() {
            json!({})
        } else {
            n.assignees.clone()
        };
        let nid: Uuid = sqlx::query_scalar(
            "INSERT INTO wf_node (version_id, code, name, kind, vote_mode, assignee_spec, field_modes, deadline_days, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8::numeric,$9,$9) RETURNING id",
        )
        .bind(version_id)
        .bind(n.code.trim())
        .bind(node_name)
        .bind(kind)
        .bind(vote_mode)
        .bind(&assignee_spec)
        .bind(&field_modes)
        .bind(&days)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        node_ids.insert(n.code.trim().to_string(), nid);
    }
    for e in &req.edges {
        let (Some(from_id), Some(to_id)) = (node_ids.get(&e.from), node_ids.get(&e.to)) else {
            return Err(err(422, "10_002_GRAPH_INVALID", "连线引用了不存在的节点"));
        };
        sqlx::query(
            "INSERT INTO wf_edge (from_id, to_id, priority, expression, is_default, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$6)",
        )
        .bind(from_id)
        .bind(to_id)
        .bind(e.priority)
        .bind(e.condition.clone().unwrap_or(json!({})))
        .bind(e.is_default)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let history_id = audit(
        tx,
        ctx,
        "wf_version.create",
        "wf_version",
        Some(version_id),
        None,
        Some(json!({"template_id": template_id, "revision": revision, "resource": template.0, "action": template.1})),
    )
    .await?;
    Ok(
        json!({"version_id": version_id, "id": version_id, "revision": revision, "row_version": 1, "history_id": history_id}),
    )
}

fn form_field_codes(form_spec: &Value) -> std::collections::HashSet<String> {
    fn collect(v: &Value, out: &mut std::collections::HashSet<String>) {
        match v {
            Value::Array(arr) => {
                for item in arr {
                    match item {
                        Value::String(s) => {
                            if !s.trim().is_empty() {
                                out.insert(s.trim().to_string());
                            }
                        }
                        Value::Object(map) => {
                            for key in ["code", "key", "field", "name"] {
                                if let Some(s) = map.get(key).and_then(Value::as_str)
                                    && !s.trim().is_empty()
                                {
                                    out.insert(s.trim().to_string());
                                    break;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Value::Object(map) => {
                for key in ["controls", "fields", "items", "editable", "required"] {
                    if let Some(inner) = map.get(key) {
                        collect(inner, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = std::collections::HashSet::new();
    collect(form_spec, &mut out);
    out
}

fn validate_node_extensions(
    n: &NodeReq,
    declared: &std::collections::HashSet<String>,
) -> AppResult<()> {
    if let Some(name) = &n.name {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 100 {
            return Err(err(422, "10_002_GRAPH_INVALID", "节点名称须为 1～100 字"));
        }
    }
    if let Some(fm) = &n.field_modes
        && !fm.is_null()
    {
        let Some(map) = fm.as_object() else {
            return Err(err(
                422,
                "10_002_GRAPH_INVALID",
                "field_modes 须为字段码到权限模式的对象",
            ));
        };
        for (field, mode) in map {
            if !declared.contains(field) {
                return Err(err(
                    422,
                    "10_002_GRAPH_INVALID",
                    &format!("field_modes 字段 {field} 未在 form_spec 声明"),
                ));
            }
            let Some(m) = mode.as_str() else {
                return Err(err(
                    422,
                    "10_002_GRAPH_INVALID",
                    "field_modes 取值须为 full/masked/hidden",
                ));
            };
            if !matches!(m, "full" | "masked" | "hidden") {
                return Err(err(
                    422,
                    "10_002_GRAPH_INVALID",
                    "field_modes 取值须为 full/masked/hidden",
                ));
            }
        }
    }
    Ok(())
}

fn validate_graph(nodes: &[NodeReq], edges: &[EdgeReq]) -> AppResult<()> {
    if nodes.is_empty() {
        return Err(err(422, "10_002_GRAPH_INVALID", "流程至少包含一个节点"));
    }
    let mut codes = std::collections::HashSet::new();
    for n in nodes {
        if n.code.trim().is_empty() || !codes.insert(n.code.trim().to_string()) {
            return Err(err(422, "10_002_GRAPH_INVALID", "节点编码重复或为空"));
        }
        if n.kind == "approve" {
            let has_assignee = n
                .assignees
                .get("employee_ids")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
                || n.assignees
                    .get("role_ids")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty());
            if !has_assignee {
                return Err(err(
                    422,
                    "10_002_GRAPH_INVALID",
                    "审批节点必须配置可选人员或角色",
                ));
            }
        }
    }
    if !nodes.iter().any(|n| n.kind == "start") || !nodes.iter().any(|n| n.kind == "end") {
        return Err(err(
            422,
            "10_002_GRAPH_INVALID",
            "流程必须包含开始和结束节点",
        ));
    }
    let mut out: std::collections::HashMap<String, Vec<&EdgeReq>> =
        std::collections::HashMap::new();
    for e in edges {
        if !codes.contains(e.from.trim()) || !codes.contains(e.to.trim()) {
            return Err(err(422, "10_002_GRAPH_INVALID", "连线引用了不存在的节点"));
        }
        out.entry(e.from.trim().to_string()).or_default().push(e);
    }
    for (from, list) in &out {
        let unconditional: Vec<_> = list
            .iter()
            .filter(|e| {
                e.condition
                    .as_ref()
                    .is_none_or(|c| c.is_null() || c.as_object().is_some_and(|m| m.is_empty()))
                    && !e.is_default
            })
            .collect();
        if unconditional.len() > 1 {
            return Err(err(
                409,
                "10_002_PATH_AMBIGUOUS",
                &format!("节点 {from} 存在多条无条件出口"),
            ));
        }
    }
    // 使用 owned 字符串做环检测，避免生命周期复杂化
    let mut owned_out: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for e in edges {
        owned_out
            .entry(e.from.trim().to_string())
            .or_default()
            .push(e.to.trim().to_string());
    }
    let mut state: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
    fn visit(
        u: &str,
        out: &std::collections::HashMap<String, Vec<String>>,
        state: &mut std::collections::HashMap<String, u8>,
    ) -> bool {
        state.insert(u.to_string(), 1);
        if let Some(nexts) = out.get(u) {
            for v in nexts {
                match state.get(v).copied().unwrap_or(0) {
                    1 => return false,
                    0 if !visit(v, out, state) => return false,
                    _ => {}
                }
            }
        }
        state.insert(u.to_string(), 2);
        true
    }
    for n in nodes {
        let c = n.code.trim();
        if state.get(c).copied().unwrap_or(0) == 0 && !visit(c, &owned_out, &mut state) {
            return Err(err(422, "10_002_GRAPH_INVALID", "流程图存在环路"));
        }
    }
    Ok(())
}

async fn resolve_candidates(
    tx: &mut Transaction<'_, Postgres>,
    node: &WfNode,
    applicant_employee: Option<Uuid>,
    now: DateTime<Utc>,
    resource: &str,
) -> AppResult<Vec<(Uuid, Option<Uuid>)>> {
    let (_id, _code, kind, _mode, assignees) = node;
    if !matches!(kind.as_str(), "approve" | "handle") {
        return Ok(Vec::new());
    }
    let mut employees: Vec<Uuid> = assignees
        .get("employee_ids")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .filter_map(|s| Uuid::parse_str(s).ok())
                .collect()
        })
        .unwrap_or_default();
    if let Some(role_ids) = assignees.get("role_ids").and_then(Value::as_array) {
        for rid in role_ids
            .iter()
            .filter_map(|v| v.as_str())
            .filter_map(|s| Uuid::parse_str(s).ok())
        {
            let mut accs: Vec<Uuid> = sqlx::query_scalar(
                "SELECT DISTINCT b.account_id FROM iam_binding b WHERE b.role_id = $1 AND b.revoked_at IS NULL AND b.starts_at <= $2 AND (b.ends_at IS NULL OR b.ends_at > $2) ORDER BY b.account_id",
            )
            .bind(rid)
            .bind(now)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            for acc in accs.drain(..) {
                if let Some(emp) = employee_of_account(tx, acc).await?
                    && !employees.contains(&emp)
                {
                    employees.push(emp);
                }
            }
        }
    }
    let mut out = Vec::new();
    for emp in employees {
        if Some(emp) == applicant_employee {
            continue; // 禁止自审：同自然人回避
        }
        if !employee_active(tx, emp).await? {
            continue;
        }
        // 限时委托：仅当前有效、未撤销、范围内委托转派
        let deleg: Option<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT id, to_id FROM wf_delegation WHERE from_id = $1 AND revoked_at IS NULL AND starts_at <= $2 AND ends_at > $2 AND (scope->'resources' IS NULL OR scope->'resources' @> to_jsonb($3::text)) ORDER BY created_at LIMIT 1",
        )
        .bind(emp)
        .bind(now)
        .bind(resource)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some((delegation_id, to_id)) = deleg {
            if !employee_active(tx, to_id).await? || Some(to_id) == applicant_employee {
                continue;
            }
            out.push((to_id, Some(delegation_id)));
        } else {
            out.push((emp, None));
        }
    }
    Ok(out)
}

async fn insert_task_for_candidate(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    instance_id: Uuid,
    step_id: Uuid,
    node: &WfNode,
    assignee: Uuid,
    delegation_id: Option<Uuid>,
) -> AppResult<Uuid> {
    let node_code = &node.1;
    let kind = if node.2 == "handle" { "handle" } else { "vote" };
    let task_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_task (step_id, principal_id, assignee_id, delegation_id, kind, selection, state, assigned_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,'{}'::jsonb,'pending',$6,$6,$6) RETURNING id",
    )
    .bind(step_id)
    .bind(assignee)
    .bind(assignee)
    .bind(delegation_id)
    .bind(kind)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some(acc) = employee_account(tx, assignee).await? {
        let _ = sqlx::query(
            "INSERT INTO desk_todo (object_type, object_id, node_key, round_no, account_id, title, urgency, status, created_at, updated_at) VALUES ('wf_instance',$1,$2,1,$3,$4,1,'open',$5,$5) ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING",
        )
        .bind(instance_id)
        .bind(format!("wf_step:{step_id}"))
        .bind(acc)
        .bind(format!("待审批任务 {node_code}"))
        .bind(ctx.now)
        .execute(&mut **tx)
        .await;
    }
    Ok(task_id)
}

async fn insert_tasks_for_step(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    instance_id: Uuid,
    step_id: Uuid,
    node: &WfNode,
    candidates: Vec<(Uuid, Option<Uuid>)>,
) -> AppResult<Vec<Uuid>> {
    let mut ids = Vec::new();
    for (assignee, delegation_id) in candidates {
        let task_id =
            insert_task_for_candidate(tx, ctx, instance_id, step_id, node, assignee, delegation_id)
                .await?;
        ids.push(task_id);
    }
    Ok(ids)
}

/// 派发指定节点：创建 wf_step 与任务；无可用审批人时返回 None（调用方挂起实例）。
async fn dispatch_node(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    instance_id: Uuid,
    node_id: Uuid,
    round_no: i32,
    applicant_employee: Option<Uuid>,
) -> AppResult<Option<Uuid>> {
    let row: Option<WfNodeRow> = sqlx::query_as(
        "SELECT id, code, kind, vote_mode, assignee_spec FROM wf_node WHERE id = $1",
    )
    .bind(node_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((nid, code, kind, vote_mode, spec)) = row else {
        return Ok(None);
    };
    let node: WfNode = (
        nid,
        code,
        kind,
        vote_mode,
        spec.unwrap_or_else(|| json!({})),
    );
    let resource: String = sqlx::query_scalar("SELECT resource FROM wf_instance WHERE id = $1")
        .bind(instance_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let step_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_step (instance_id, node_id, round_no, branch_key, state, started_at, created_at, updated_at) VALUES ($1,$2,$3,'main','processing',$4,$4,$4) RETURNING id",
    )
    .bind(instance_id)
    .bind(node_id)
    .bind(round_no)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let candidates = resolve_candidates(tx, &node, applicant_employee, ctx.now, &resource).await?;
    if candidates.is_empty() {
        sqlx::query("UPDATE wf_step SET state = 'pending', updated_at = $2 WHERE id = $1")
            .bind(step_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        return Ok(None);
    }
    if node.3.as_deref() == Some("sequential") {
        // 串签：仅激活首位候选人，其余候选人队列写入 required_branches 待前序同意后逐个激活
        let queue: Vec<Value> = candidates
            .iter()
            .map(|(assignee, delegation_id)| {
                json!({"assignee": assignee, "delegation_id": delegation_id})
            })
            .collect();
        sqlx::query("UPDATE wf_step SET required_branches = $2, updated_at = $3 WHERE id = $1")
            .bind(step_id)
            .bind(json!({"queue": queue, "next": 1}))
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        let (assignee, delegation_id) = candidates[0];
        insert_task_for_candidate(
            tx,
            ctx,
            instance_id,
            step_id,
            &node,
            assignee,
            delegation_id,
        )
        .await?;
        return Ok(Some(step_id));
    }
    let tasks = insert_tasks_for_step(tx, ctx, instance_id, step_id, &node, candidates).await?;
    if tasks.is_empty() {
        sqlx::query("UPDATE wf_step SET state = 'pending', updated_at = $2 WHERE id = $1")
            .bind(step_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        return Ok(None);
    }
    Ok(Some(step_id))
}

async fn node_by_id(tx: &mut Transaction<'_, Postgres>, node_id: Uuid) -> AppResult<WfNode> {
    let row: Option<WfNodeRow> = sqlx::query_as(
        "SELECT id, code, kind, vote_mode, assignee_spec FROM wf_node WHERE id = $1",
    )
    .bind(node_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (id, code, kind, vote_mode, spec) = row.ok_or_else(ApiError::not_found)?;
    Ok((id, code, kind, vote_mode, spec.unwrap_or_else(|| json!({}))))
}

fn condition_matches(cond: &Value, snapshot: &Value) -> bool {
    let Some(obj) = cond.as_object() else {
        return true;
    };
    if obj.is_empty() {
        return true;
    }
    let field = obj.get("field").and_then(Value::as_str).unwrap_or("");
    let op = obj.get("operator").and_then(Value::as_str).unwrap_or("eq");
    let expected = obj.get("value").cloned().unwrap_or(Value::Null);
    let actual = snapshot.get(field).cloned().unwrap_or(Value::Null);
    match op {
        "eq" => {
            actual == expected
                || actual.to_string().trim_matches('"') == expected.to_string().trim_matches('"')
        }
        "ne" => actual != expected,
        "gt" | "gte" | "lt" | "lte" => {
            let a = actual
                .as_str()
                .or_else(|| actual.as_number().map(|_| ""))
                .unwrap_or("");
            let a = if a.is_empty() {
                actual.to_string()
            } else {
                a.to_string()
            };
            let e = expected.to_string().trim_matches('"').to_string();
            let (Ok(x), Ok(y)) = (
                a.parse::<bigdecimal::BigDecimal>(),
                e.parse::<bigdecimal::BigDecimal>(),
            ) else {
                return false;
            };
            match op {
                "gt" => x > y,
                "gte" => x >= y,
                "lt" => x < y,
                _ => x <= y,
            }
        }
        _ => false,
    }
}

async fn next_node_id(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    from_node_id: Uuid,
    snapshot: &Value,
) -> AppResult<Option<Uuid>> {
    let mut current_from = from_node_id;
    for _ in 0..64 {
        let edges: Vec<(Uuid, i32, Value, bool)> = sqlx::query_as(
            "SELECT to_id, priority, expression, is_default FROM wf_edge WHERE from_id = $1 ORDER BY is_default ASC, priority ASC",
        )
        .bind(current_from)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let mut default_to = None;
        let mut chosen = None;
        for (to_id, _prio, expr, is_default) in edges {
            if is_default {
                default_to = Some(to_id);
                continue;
            }
            if condition_matches(&expr, snapshot) {
                chosen = Some(to_id);
                break;
            }
        }
        let Some(to_id) = chosen.or(default_to) else {
            return Ok(None);
        };
        let kind: Option<String> =
            sqlx::query_scalar("SELECT kind FROM wf_node WHERE id = $1 AND version_id = $2")
                .bind(to_id)
                .bind(version_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        match kind.as_deref() {
            Some("condition") | Some("parallel") | Some("join") | Some("cc") => {
                current_from = to_id;
            }
            _ => return Ok(Some(to_id)),
        }
    }
    Ok(None)
}

/// API-10-003 模拟审批
pub async fn simulate(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    req: &SimulateReq,
    expected: i64,
) -> AppResult<Value> {
    let sample = &req.sample;
    for key in ["dept_id", "amount", "entity_id", "applicant_id"] {
        if sample.get(key).is_none_or(Value::is_null) {
            return Err(err(422, "10_003_SAMPLE_INCOMPLETE", "样本缺少关键字段"));
        }
    }
    let version: Option<(Uuid, String, i64)> =
        sqlx::query_as("SELECT template_id, state, row_version FROM wf_version WHERE id = $1")
            .bind(version_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((template_id, _state, row_version)) = version else {
        return Err(ApiError::not_found());
    };
    require_version(expected, row_version)?;
    let template_resource: String =
        sqlx::query_scalar("SELECT resource FROM wf_template WHERE id = $1")
            .bind(template_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let applicant_account = sample
        .get("applicant_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok());
    let applicant_employee = match applicant_account {
        Some(a) => employee_of_account(tx, a).await?,
        None => None,
    };
    let raw_nodes: Vec<WfNodeRow> = sqlx::query_as(
        "SELECT id, code, kind, vote_mode, assignee_spec FROM wf_node WHERE version_id = $1 ORDER BY created_at, id",
    )
    .bind(version_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let nodes: Vec<WfNode> = raw_nodes
        .into_iter()
        .map(|(id, code, kind, vote_mode, spec)| {
            (id, code, kind, vote_mode, spec.unwrap_or_else(|| json!({})))
        })
        .collect();
    let Some(start) = nodes.iter().find(|n| n.2 == "start") else {
        return Err(err(422, "10_002_GRAPH_INVALID", "缺少开始节点"));
    };
    let mut trace = Vec::new();
    let mut issues = Vec::new();
    if !nodes.iter().any(|n| n.2 == "approve") {
        issues.push("流程至少包含一个审批节点".to_string());
    }
    let mut current = Some(start.0);
    let mut visited = std::collections::HashSet::new();
    let mut passed = issues.is_empty();
    while let Some(node_id) = current {
        if !visited.insert(node_id) {
            issues.push("流程图存在环路".to_string());
            passed = false;
            break;
        }
        let Some(node) = nodes.iter().find(|n| n.0 == node_id) else {
            break;
        };
        if matches!(node.2.as_str(), "approve" | "handle") {
            let cands =
                resolve_candidates(tx, node, applicant_employee, ctx.now, &template_resource)
                    .await?;
            if cands.is_empty() {
                issues.push(format!(
                    "节点 {} 无可用审批人（含自审回避与委托校验）",
                    node.1
                ));
                passed = false;
            }
            trace.push(
                json!({"node": node.1, "reason": format!("匹配到 {} 名可选审批人", cands.len())}),
            );
        } else {
            trace.push(json!({"node": node.1, "reason": format!("{} 节点", node.2)}));
        }
        if node.2 == "end" {
            break;
        }
        current = next_node_id(tx, version_id, node_id, sample).await?;
        if current.is_none() && node.2 != "end" {
            issues.push(format!("节点 {} 无可用出口", node.1));
            passed = false;
        }
    }
    let sim_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_simulation (version_id, tester_id, sample, trace, passed, issues, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$7) RETURNING id",
    )
    .bind(version_id)
    .bind(ctx.principal.employee_id.ok_or_else(|| ApiError::forbidden("缺少有效员工任职"))?)
    .bind(sample)
    .bind(json!(trace))
    .bind(passed)
    .bind(json!(issues))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = audit(
        tx,
        ctx,
        "wf_simulation.create",
        "wf_simulation",
        Some(sim_id),
        None,
        Some(json!({"version_id": version_id, "passed": passed, "issues": issues})),
    )
    .await?;
    Ok(
        json!({"simulation_id": sim_id, "id": sim_id, "trace": trace, "passed": passed, "issues": issues, "row_version": 1, "history_id": history_id}),
    )
}

/// API-10-004 发布流程
pub async fn publish(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    req: &PublishReq,
    expected: i64,
) -> AppResult<Value> {
    require_text("reason", &req.reason, 1, 300)?;
    let row: Option<(Uuid, i32, String, Uuid, i32, i64, i32)> = sqlx::query_as(
        "SELECT v.template_id, v.revision, v.state, v.owner_id, v.priority, v.row_version, COALESCE((SELECT MAX(v2.priority) FROM wf_version v2 JOIN wf_template t2 ON t2.id = v2.template_id WHERE t2.resource = t.resource AND t2.action = t.action AND v2.state = 'published'), -999999) FROM wf_version v JOIN wf_template t ON t.id = v.template_id WHERE v.id = $1 FOR UPDATE OF v",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((template_id, revision, state, owner_id, priority, row_version, max_pub_priority)) =
        row
    else {
        return Err(ApiError::not_found());
    };
    if state != "draft" {
        return Err(err(422, "10_004_STATE", "仅草稿版本可发布"));
    }
    require_version(expected, row_version)?;
    if Some(owner_id) == ctx.principal.employee_id {
        return Err(err(409, "10_004_MATCH_CONFLICT", "复核人与编制人须分离"));
    }
    let has_approve: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM wf_node WHERE version_id = $1 AND kind = 'approve')",
    )
    .bind(version_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !has_approve {
        return Err(err(
            422,
            "10_004_GRAPH_INVALID",
            "流程版本至少包含一个审批节点",
        ));
    }
    let sim: Option<(bool, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT passed, created_at, row_version FROM wf_simulation WHERE id = $1 AND version_id = $2",
    )
    .bind(req.simulation_id)
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((passed, sim_at, _)) = sim else {
        return Err(err(
            422,
            "10_004_STALE_SIMULATION",
            "验证结果不存在或不属于当前版本",
        ));
    };
    if !passed || sim_at < ctx.now - chrono::Duration::days(30) {
        return Err(err(422, "10_004_STALE_SIMULATION", "验证未通过或已失效"));
    }
    if max_pub_priority >= priority {
        return Err(err(
            409,
            "10_004_MATCH_CONFLICT",
            "匹配范围与已发布版本冲突",
        ));
    }
    let rv = row_version + 1;
    let updated = sqlx::query(
        "UPDATE wf_version SET state = 'published', reviewer_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 AND row_version = $4",
    )
    .bind(version_id)
    .bind(ctx.principal.employee_id.ok_or_else(|| ApiError::forbidden("缺少有效员工任职"))?)
    .bind(ctx.now)
    .bind(expected)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if updated.rows_affected() == 0 {
        return Err(stale_version(row_version));
    }
    let history_id = audit(
        tx,
        ctx,
        "wf_version.sm1002-1-a01",
        "wf_version",
        Some(version_id),
        Some(json!({"state": state, "row_version": row_version})),
        Some(json!({"state": "published", "simulation_id": req.simulation_id, "reason": req.reason.trim()})),
    )
    .await?;
    let _ = template_id;
    Ok(
        json!({"id": version_id, "revision": revision, "state": "published", "row_version": rv, "action_code": "sm1002-1-a01", "history_id": history_id}),
    )
}

async fn find_published_version(
    tx: &mut Transaction<'_, Postgres>,
    resource: &str,
    action: &str,
    now: DateTime<Utc>,
) -> AppResult<Option<(Uuid, Uuid, Uuid)>> {
    let row: Option<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT v.id, v.template_id, v.owner_id FROM wf_version v JOIN wf_template t ON t.id = v.template_id WHERE t.resource = $1 AND t.action = $2 AND t.active = true AND v.state = 'published' AND v.starts_at <= $3 AND (v.ends_at IS NULL OR v.ends_at > $3) ORDER BY v.priority DESC, v.revision DESC LIMIT 1",
    )
    .bind(resource)
    .bind(action)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(row)
}

/// API-10-005 预览审批路径
pub async fn preview(
    tx: &mut Transaction<'_, Postgres>,
    _ctx: &WriteCtx<'_>,
    req: &PreviewReq,
) -> AppResult<Value> {
    let (resource, action) = canonical_resource_action(&req.resource, &req.action)
        .map_err(|e| err(422, "10_005_NO_TEMPLATE", &e.message))?;
    let Some((version_id, _tid, _owner)) =
        find_published_version(tx, resource, action, _ctx.now).await?
    else {
        return Err(err(422, "10_005_NO_TEMPLATE", "无匹配的已发布流程版本"));
    };
    let raw_nodes: Vec<(String, String, Option<Value>)> = sqlx::query_as(
        "SELECT code, kind, assignee_spec FROM wf_node WHERE version_id = $1 ORDER BY created_at, id",
    )
    .bind(version_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let nodes: Vec<(String, String, Value)> = raw_nodes
        .into_iter()
        .map(|(code, kind, spec)| (code, kind, spec.unwrap_or_else(|| json!({}))))
        .collect();
    let path: Vec<Value> = nodes
        .iter()
        .filter(|n| matches!(n.1.as_str(), "approve" | "handle"))
        .map(|n| json!({"node": n.0, "roles": n.2.get("role_ids").cloned().unwrap_or(json!([])), "employees": n.2.get("employee_ids").cloned().unwrap_or(json!([]))}))
        .collect();
    let mut warnings = Vec::new();
    if let Some(cur) = business_row_version(tx, resource, req.object_id).await?
        && cur != req.source_version
    {
        warnings.push("原单版本已变化，提交前需刷新".to_string());
    }
    Ok(json!({"version_id": version_id, "path": path, "warnings": warnings}))
}

fn mask_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.is_empty() {
        return "***".to_string();
    }
    let mut out = String::new();
    out.push(chars[0]);
    out.push_str("**");
    out
}

async fn finalize_approved(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    instance_id: Uuid,
    applicant_id: Uuid,
) -> AppResult<Vec<Uuid>> {
    let row: Option<FinalizeRow> = sqlx::query_as(
        "SELECT resource, object_id, source_version, action, form_snapshot, state, number, version_id FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(instance_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((resource, object_id, source_version, action, snapshot, state, _number, version_id)) =
        row
    else {
        return Err(ApiError::not_found());
    };
    if state != "processing" {
        return Err(err(422, "10_007_STATE", "实例当前状态不可通过"));
    }
    let spec = hope_iam::binding::spec_for(&resource, &action)
        .ok_or_else(|| err(422, "10_006_ACTION_NOT_REGISTERED", "审批绑定不在白名单"))?;
    // 审批决定前再次逐字段核对业务行快照，防止批 100 执行 99999
    if !spec.required_snapshot_fields.is_empty() {
        let Some(current) =
            hope_iam::binding::snapshot_for(tx, spec.binding_resource, object_id).await?
        else {
            return Err(err(409, "10_007_SOURCE_STALE", "原单不存在或无法核对快照"));
        };
        hope_iam::binding::compare_snapshot_fields(
            &snapshot,
            &current,
            spec.required_snapshot_fields,
        )
        .map_err(|msg| err(409, "10_007_SOURCE_STALE", &msg))?;
    }
    let rv: i64 = sqlx::query_scalar(
        "UPDATE wf_instance SET state = 'approved', decided_by = $2, decided_at = $3, ended_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1 RETURNING row_version",
    )
    .bind(instance_id)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 关闭待办
    sqlx::query("UPDATE desk_todo SET status = 'done', updated_at = $2 WHERE object_type = 'wf_instance' AND object_id = $1 AND status = 'open'")
        .bind(instance_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let operation_key = format!("{resource}:{object_id}:{source_version}:{action}");
    let execution_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_execution (instance_id, operation_key, state, attempts, created_at, updated_at) VALUES ($1,$2,'pending',0,$3,$3) ON CONFLICT (operation_key) DO UPDATE SET updated_at = wf_execution.updated_at RETURNING id",
    )
    .bind(instance_id)
    .bind(&operation_key)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 抄送节点：审批通过后为 cc 节点配置人员生成抄送记录
    let cc_nodes: Vec<(Option<Value>,)> =
        sqlx::query_as("SELECT assignee_spec FROM wf_node WHERE version_id = $1 AND kind = 'cc'")
            .bind(version_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    for (spec_val,) in cc_nodes {
        let Some(spec_val) = spec_val else { continue };
        for emp in spec_val
            .get("employee_ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .filter_map(|s| Uuid::parse_str(s).ok())
        {
            if let Some(acc) = employee_account(tx, emp).await? {
                sqlx::query(
                    "INSERT INTO wf_cc (instance_id, recipient_id, event_key, sent_at, created_at, updated_at) VALUES ($1,$2,'approved',$3,$3,$3) ON CONFLICT (instance_id, recipient_id, event_key) DO NOTHING",
                )
                .bind(instance_id)
                .bind(acc)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
        }
    }
    audit(
        tx,
        ctx,
        "wf_instance.sm1006-1-a06",
        "wf_instance",
        Some(instance_id),
        Some(json!({"state": "processing"})),
        Some(json!({"state": "approved", "row_version": rv, "applicant_id": applicant_id, "execution_id": execution_id})),
    )
    .await?;
    // 批后执行器：白名单命令立即执行；未知/未实现命令保留 pending 待 Worker
    if spec.wf_execution_command.is_some() {
        let _ = run_execution(tx, ctx, execution_id).await?;
    }
    Ok(vec![execution_id])
}

enum ExecFailure {
    Failed(&'static str, String),
    Unknown(&'static str, String),
}

struct ExecOutcome<'a> {
    state_before: &'a str,
    next_state: &'a str,
    attempts: i32,
    last_error: Option<&'a str>,
    business_ref: Option<&'a str>,
}

async fn set_execution_outcome(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    execution_id: Uuid,
    outcome: ExecOutcome<'_>,
) -> AppResult<()> {
    sqlx::query(
        "UPDATE wf_execution SET state = $2, attempts = $3, last_error = $4, business_ref = COALESCE($5, business_ref), completed_at = CASE WHEN $2 = 'success' THEN $6 ELSE completed_at END, updated_at = $6, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(execution_id)
    .bind(outcome.next_state)
    .bind(outcome.attempts)
    .bind(outcome.last_error)
    .bind(outcome.business_ref)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let action_code = match outcome.next_state {
        "success" => "wf_execution.sm1014-1-a03",
        "failed" => "wf_execution.sm1014-1-a05",
        _ => "wf_execution.sm1014-1-a07",
    };
    audit(
        tx,
        ctx,
        action_code,
        "wf_execution",
        Some(execution_id),
        Some(json!({"state": outcome.state_before, "attempts": outcome.attempts})),
        Some(json!({"state": outcome.next_state, "last_error": outcome.last_error, "business_ref": outcome.business_ref})),
    )
    .await?;
    Ok(())
}

type OpPlanRow = (
    Uuid,
    Uuid,
    i64,
    String,
    String,
    &'static str,
    &'static str,
    String,
);

/// 执行并核实一条 wf_execution：统一消费审批 + 更新原单（支持合同版本/变更与工单商务确认）。
/// 明确失败落 failed；结果无法判定（如重试时原单已处于目标态但归属不明、命令未注册处理器）落 unknown 待 012 核实。
pub async fn run_execution(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    execution_id: Uuid,
) -> AppResult<&'static str> {
    let row: Option<(Uuid, String, String, i32)> = sqlx::query_as(
        "SELECT instance_id, operation_key, state, attempts FROM wf_execution WHERE id = $1 FOR UPDATE",
    )
    .bind(execution_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((instance_id, _key, state, attempts)) = row else {
        return Err(ApiError::not_found());
    };
    if state == "success" {
        return Ok("success");
    }
    if state == "unknown" {
        // 未知结果只能通过 012 核实，禁止执行器自动重跑
        return Ok("unknown");
    }
    if state == "failed" {
        return Ok("failed");
    }
    let inst: Option<ExecutionInstRow> = sqlx::query_as(
        "SELECT resource, object_id, source_version, action, form_snapshot, state, applicant_id, consumed_at, number, decided_at FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(instance_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((
        resource,
        object_id,
        source_version,
        action,
        snapshot,
        inst_state,
        _applicant,
        consumed_at,
        number,
        _decided_at,
    )) = inst
    else {
        return Err(ApiError::not_found());
    };
    if inst_state != "approved" {
        return Err(err(422, "10_013_STATE", "审批实例未通过，不能执行"));
    }
    let spec = hope_iam::binding::spec_for(&resource, &action)
        .ok_or_else(|| err(422, "10_006_ACTION_NOT_REGISTERED", "审批绑定不在白名单"))?;
    let Some(command) = spec.wf_execution_command else {
        return Ok("pending");
    };
    let next_attempts = if state == "running" {
        attempts
    } else {
        attempts + 1
    };
    // 原单版本与快照校验
    if let Some(cur) = business_row_version(tx, spec.binding_resource, object_id).await?
        && cur != source_version
    {
        set_execution_outcome(
            tx,
            ctx,
            execution_id,
            ExecOutcome {
                state_before: &state,
                next_state: "failed",
                attempts: next_attempts,
                last_error: Some("SOURCE_STALE: 原单版本已变化"),
                business_ref: None,
            },
        )
        .await?;
        return Ok("failed");
    }
    if !spec.required_snapshot_fields.is_empty() {
        let Some(current) =
            hope_iam::binding::snapshot_for(tx, spec.binding_resource, object_id).await?
        else {
            set_execution_outcome(
                tx,
                ctx,
                execution_id,
                ExecOutcome {
                    state_before: &state,
                    next_state: "failed",
                    attempts: next_attempts,
                    last_error: Some("SNAPSHOT_MISSING: 原单不存在"),
                    business_ref: None,
                },
            )
            .await?;
            return Ok("failed");
        };
        if let Err(msg) = hope_iam::binding::compare_snapshot_fields(
            &snapshot,
            &current,
            spec.required_snapshot_fields,
        ) {
            let err_text = format!("SNAPSHOT_MISMATCH: {msg}");
            set_execution_outcome(
                tx,
                ctx,
                execution_id,
                ExecOutcome {
                    state_before: &state,
                    next_state: "failed",
                    attempts: next_attempts,
                    last_error: Some(&err_text),
                    business_ref: None,
                },
            )
            .await?;
            return Ok("failed");
        }
    }
    let mut business_ref: Option<String> = None;
    let result: Result<(), ExecFailure> = match command {
        "contract.version.approve" => {
            let rv = business_row_version(tx, "ct_version", object_id).await?;
            if rv != Some(source_version) {
                Err(ExecFailure::Failed(
                    "SOURCE_STALE",
                    "合同版本版本已变化".into(),
                ))
            } else {
                let cur: Option<(String, Option<Uuid>)> = sqlx::query_as(
                    "SELECT state, approval_id FROM ct_version WHERE id = $1 FOR UPDATE",
                )
                .bind(object_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                match cur {
                    None => Err(ExecFailure::Failed("SOURCE_STALE", "合同版本不存在".into())),
                    Some((st, aid)) if st == "locked" => {
                        if aid == Some(instance_id) {
                            business_ref = Some(format!("ct_version:{object_id}"));
                            Ok(())
                        } else if state == "running" {
                            Err(ExecFailure::Unknown(
                                "AMBIGUOUS_RESULT",
                                "合同版本已锁定但审批归属不明，须人工核实".into(),
                            ))
                        } else {
                            Err(ExecFailure::Failed(
                                "SOURCE_STALE",
                                "合同版本不在待审状态".into(),
                            ))
                        }
                    }
                    Some((st, _)) if st != "review" => Err(ExecFailure::Failed(
                        "SOURCE_STALE",
                        "合同版本不在待审状态".into(),
                    )),
                    Some(_) => {
                        sqlx::query("UPDATE ct_version SET state = 'locked', approval_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
                            .bind(object_id)
                            .bind(instance_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                        business_ref = Some(format!("ct_version:{object_id}"));
                        Ok(())
                    }
                }
            }
        }
        "contract.change.approve" => {
            let rv = business_row_version(tx, "ct_change", object_id).await?;
            if rv != Some(source_version) {
                Err(ExecFailure::Failed(
                    "SOURCE_STALE",
                    "合同变更版本已变化".into(),
                ))
            } else {
                let cur: Option<(String, Option<Uuid>)> = sqlx::query_as(
                    "SELECT status, approval_id FROM ct_change WHERE id = $1 FOR UPDATE",
                )
                .bind(object_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                match cur {
                    None => Err(ExecFailure::Failed("SOURCE_STALE", "合同变更不存在".into())),
                    Some((st, aid)) if st == "signing" => {
                        if aid == Some(instance_id) {
                            business_ref = Some(format!("ct_change:{object_id}"));
                            Ok(())
                        } else if state == "running" {
                            Err(ExecFailure::Unknown(
                                "AMBIGUOUS_RESULT",
                                "合同变更已签署但审批归属不明，须人工核实".into(),
                            ))
                        } else {
                            Err(ExecFailure::Failed(
                                "SOURCE_STALE",
                                "合同变更不在待审状态".into(),
                            ))
                        }
                    }
                    Some((st, _)) if st != "review" => Err(ExecFailure::Failed(
                        "SOURCE_STALE",
                        "合同变更不在待审状态".into(),
                    )),
                    Some(_) => {
                        sqlx::query("UPDATE ct_change SET status = 'signing', approval_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
                            .bind(object_id)
                            .bind(instance_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                        business_ref = Some(format!("ct_change:{object_id}"));
                        Ok(())
                    }
                }
            }
        }
        "ticket.charge.approve" => {
            let rv = business_row_version(tx, "svc_charge", object_id).await?;
            if rv != Some(source_version) {
                Err(ExecFailure::Failed(
                    "SOURCE_STALE",
                    "工单商务确认版本已变化".into(),
                ))
            } else {
                let cur: Option<(String, Option<Uuid>)> = sqlx::query_as(
                    "SELECT status, approval_id FROM svc_charge WHERE id = $1 FOR UPDATE",
                )
                .bind(object_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                match cur {
                    None => Err(ExecFailure::Failed(
                        "SOURCE_STALE",
                        "工单商务确认不存在".into(),
                    )),
                    Some((st, aid)) if st == "offered" => {
                        if aid == Some(instance_id) {
                            business_ref = Some(format!("svc_charge:{object_id}"));
                            Ok(())
                        } else if state == "running" {
                            Err(ExecFailure::Unknown(
                                "AMBIGUOUS_RESULT",
                                "工单商务确认已报价但审批归属不明，须人工核实".into(),
                            ))
                        } else {
                            Err(ExecFailure::Failed(
                                "SOURCE_STALE",
                                "工单商务确认不在待审批状态".into(),
                            ))
                        }
                    }
                    Some((st, _)) if st != "pending" => Err(ExecFailure::Failed(
                        "SOURCE_STALE",
                        "工单商务确认不在待审批状态".into(),
                    )),
                    Some(_) => {
                        sqlx::query("UPDATE svc_charge SET status = 'offered', approval_id = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
                            .bind(object_id)
                            .bind(instance_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                        business_ref = Some(format!("svc_charge:{object_id}"));
                        Ok(())
                    }
                }
            }
        }
        "knowledge.revision.approve" => {
            let rv = business_row_version(tx, "kb_revision", object_id).await?;
            if rv != Some(source_version) {
                Err(ExecFailure::Failed(
                    "SOURCE_STALE",
                    "知识修订版本已变化".into(),
                ))
            } else {
                let cur: Option<(String, Option<Uuid>)> = sqlx::query_as(
                    "SELECT state, approval_id FROM kb_revision WHERE id = $1 FOR UPDATE",
                )
                .bind(object_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                match cur {
                    None => Err(ExecFailure::Failed("SOURCE_STALE", "知识修订不存在".into())),
                    Some((st, aid)) if st == "approved" => {
                        if aid == Some(instance_id) {
                            business_ref = Some(format!("kb_revision:{object_id}"));
                            Ok(())
                        } else {
                            Err(ExecFailure::Failed(
                                "SOURCE_STALE",
                                "知识修订已由其他流程核准".into(),
                            ))
                        }
                    }
                    Some((st, aid)) if st == "reviewing" && aid == Some(instance_id) => {
                        sqlx::query(
                            "UPDATE kb_revision SET state = 'approved', human_checked = true, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
                        )
                        .bind(object_id)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                        audit(
                            tx,
                            ctx,
                            "kb_revision.sm1104-1-a04",
                            "kb_revision",
                            Some(object_id),
                            Some(json!({"state": "reviewing"})),
                            Some(json!({"state": "approved", "approval_id": instance_id, "reason": "审批流程终态驱动"})),
                        )
                        .await?;
                        business_ref = Some(format!("kb_revision:{object_id}"));
                        Ok(())
                    }
                    Some((st, _)) if st == "returned" => {
                        Err(ExecFailure::Failed("SOURCE_STALE", "知识修订已退回".into()))
                    }
                    Some(_) => Err(ExecFailure::Failed(
                        "SOURCE_STALE",
                        "知识修订不在待审状态".into(),
                    )),
                }
            }
        }
        "ai.operation.execute" => {
            use sha2::{Digest, Sha256};
            let op = sqlx::query(
                "SELECT state, preview, preview_hash, row_version, approval_id, tool_id, initiated_by FROM ai_operation WHERE id = $1 FOR UPDATE",
            )
            .bind(object_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let Some(op) = op else {
                return Err(ApiError::internal("ai_operation 不存在"));
            };
            let st: String = op.try_get("state").map_err(ApiError::internal)?;
            let preview: Value = op.try_get("preview").map_err(ApiError::internal)?;
            let preview_hash: Option<String> = op.try_get("preview_hash").ok().flatten();
            let op_rv: i64 = op.try_get("row_version").map_err(ApiError::internal)?;
            let op_approval: Option<Uuid> = op.try_get("approval_id").ok().flatten();
            let tool_id: Uuid = op.try_get("tool_id").map_err(ApiError::internal)?;
            let initiator: Option<Uuid> = op.try_get("initiated_by").ok().flatten();
            if matches!(st.as_str(), "success" | "partial" | "failed") {
                if op_approval == Some(instance_id) {
                    business_ref = Some(format!("ai_operation:{object_id}"));
                    Ok(())
                } else {
                    Err(ExecFailure::Failed(
                        "SOURCE_STALE",
                        "操作单已由其他流程处理".into(),
                    ))
                }
            } else if st == "unknown" || st == "running" {
                Err(ExecFailure::Unknown(
                    "AMBIGUOUS_RESULT",
                    "操作单执行状态不明，须人工核实".into(),
                ))
            } else if st != "reviewing" {
                Err(ExecFailure::Failed(
                    "SOURCE_STALE",
                    "操作单不在待审批状态".into(),
                ))
            } else if op_rv != source_version {
                Err(ExecFailure::Failed(
                    "SOURCE_STALE",
                    "操作单版本已变化".into(),
                ))
            } else if op_approval != Some(instance_id) {
                Err(ExecFailure::Failed(
                    "STALE_APPROVAL",
                    "审批归属与操作单不一致".into(),
                ))
            } else {
                let approved_hash = snapshot
                    .get("preview_hash")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let mut h = Sha256::new();
                h.update(
                    serde_json::to_string(&preview)
                        .unwrap_or_default()
                        .as_bytes(),
                );
                let recomputed = hex::encode(h.finalize());
                if approved_hash.is_empty()
                    || preview_hash.as_deref() != Some(approved_hash)
                    || recomputed != approved_hash
                {
                    sqlx::query(
                        "UPDATE ai_operation SET state = 'invalid', row_version = row_version + 1, updated_at = $2 WHERE id = $1",
                    )
                    .bind(object_id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    sqlx::query(
                        "UPDATE ai_operation_item SET state = 'failed', reason = '预览摘要不一致未执行', row_version = row_version + 1, updated_at = $2 WHERE operation_id = $1 AND state IN ('pending','unknown')",
                    )
                    .bind(object_id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    audit(
                        tx,
                        ctx,
                        "ai_operation.invalid",
                        "ai_operation",
                        Some(object_id),
                        Some(json!({"state": "reviewing"})),
                        Some(json!({"state": "invalid", "reason": "PREVIEW_CHANGED", "action_code": "sm1214-1-a07"})),
                    )
                    .await?;
                    Err(ExecFailure::Failed(
                        "PREVIEW_CHANGED",
                        "预览快照已变化，须重新预览确认".into(),
                    ))
                } else {
                    // 工具与发起人仍然有效
                    let tool_ok: Option<(bool, String)> = sqlx::query_as(
                        "SELECT enabled, method FROM ai_tool WHERE id = $1 FOR SHARE",
                    )
                    .bind(tool_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                    let tool_ok = tool_ok.is_some_and(|(en, m)| {
                        en && !m.to_ascii_lowercase().contains("approve")
                            && !m.to_ascii_lowercase().contains("grant")
                    });
                    let account_ok: bool = match initiator {
                        Some(acc) => sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM iam_account WHERE id = $1 AND state = 'active')",
                        )
                        .bind(acc)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?,
                        None => false,
                    };
                    if !tool_ok || !account_ok {
                        sqlx::query(
                            "UPDATE ai_operation SET state = 'invalid', row_version = row_version + 1, updated_at = $2 WHERE id = $1",
                        )
                        .bind(object_id)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                        sqlx::query(
                            "UPDATE ai_operation_item SET state = 'failed', reason = '工具或发起人授权已失效未执行', row_version = row_version + 1, updated_at = $2 WHERE operation_id = $1 AND state IN ('pending','unknown')",
                        )
                        .bind(object_id)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                        audit(
                            tx,
                            ctx,
                            "ai_operation.invalid",
                            "ai_operation",
                            Some(object_id),
                            Some(json!({"state": "reviewing"})),
                            Some(json!({"state": "invalid", "reason": "AUTH_INVALID", "action_code": "sm1214-1-a07"})),
                        )
                        .await?;
                        Err(ExecFailure::Failed(
                            "AUTH_INVALID",
                            "工具或发起人授权已失效".into(),
                        ))
                    } else {
                        let items = preview
                            .get("items")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        let rows = sqlx::query(
                            "SELECT id, object_id, expected_version, state FROM ai_operation_item WHERE operation_id = $1 ORDER BY seq FOR UPDATE",
                        )
                        .bind(object_id)
                        .fetch_all(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                        let col_for =
                            |res: &str| -> Option<(&'static str, &'static str, &'static str)> {
                                match res {
                                    "crm_opportunity" => {
                                        Some(("crm_opportunity", "remark", "crm_opportunity"))
                                    }
                                    "crm_contact" => Some(("crm_contact", "note", "crm_contact")),
                                    "crm_intent" => Some(("crm_intent", "note", "crm_intent")),
                                    _ => None,
                                }
                            };
                        let mut plan: Vec<OpPlanRow> = Vec::new();
                        let mut precheck_ok = true;
                        for r in &rows {
                            let iid: Uuid = r.try_get("id").map_err(ApiError::internal)?;
                            let oid: Uuid = r.try_get("object_id").map_err(ApiError::internal)?;
                            let exp: i64 =
                                r.try_get("expected_version").map_err(ApiError::internal)?;
                            let isstate: String = r.try_get("state").map_err(ApiError::internal)?;
                            if isstate != "pending" {
                                continue;
                            }
                            let it = items.iter().find(|x| {
                                x.get("object_id").and_then(|v| v.as_str())
                                    == Some(&oid.to_string())
                            });
                            let Some(it) = it else {
                                precheck_ok = false;
                                break;
                            };
                            let res = it.get("resource").and_then(|v| v.as_str()).unwrap_or("");
                            let Some((table, col, res_name)) = col_for(res) else {
                                precheck_ok = false;
                                break;
                            };
                            let val = it
                                .get("after")
                                .and_then(|a| a.get(col))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let cur: Option<i64> = sqlx::query_scalar(&format!(
                                "SELECT row_version FROM {table} WHERE id = $1"
                            ))
                            .bind(oid)
                            .fetch_optional(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                            if cur != Some(exp) {
                                precheck_ok = false;
                                break;
                            }
                            plan.push((
                                iid,
                                oid,
                                exp,
                                val,
                                res_name.to_string(),
                                table,
                                col,
                                res.to_string(),
                            ));
                        }
                        if !precheck_ok {
                            sqlx::query(
                                "UPDATE ai_operation SET state = 'invalid', row_version = row_version + 1, updated_at = $2 WHERE id = $1",
                            )
                            .bind(object_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                            sqlx::query(
                                "UPDATE ai_operation_item SET state = 'failed', reason = '原单版本变化或预览范围失效未执行', row_version = row_version + 1, updated_at = $2 WHERE operation_id = $1 AND state IN ('pending','unknown')",
                            )
                            .bind(object_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                            audit(
                                tx,
                                ctx,
                                "ai_operation.invalid",
                                "ai_operation",
                                Some(object_id),
                                Some(json!({"state": "reviewing"})),
                                Some(json!({"state": "invalid", "reason": "PREVIEW_CHANGED", "action_code": "sm1214-1-a07"})),
                            )
                            .await?;
                            Err(ExecFailure::Failed(
                                "PREVIEW_CHANGED",
                                "原单版本变化或预览范围失效，须重新预览确认".into(),
                            ))
                        } else {
                            let mut failed = 0usize;
                            for (iid, oid, exp, val, _res, table, col, _raw) in &plan {
                                let sql = format!(
                                    "UPDATE {table} SET {col} = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1 AND row_version = $4 RETURNING row_version"
                                );
                                let nv: Option<i64> = sqlx::query_scalar(&sql)
                                    .bind(oid)
                                    .bind(val)
                                    .bind(ctx.now)
                                    .bind(exp)
                                    .fetch_optional(&mut **tx)
                                    .await
                                    .map_err(ApiError::internal)?;
                                match nv {
                                    Some(nv) => {
                                        let rref = format!("{table}:{oid}#{nv}");
                                        sqlx::query(
                                            "UPDATE ai_operation_item SET state = 'success', result_ref = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
                                        )
                                        .bind(iid)
                                        .bind(&rref)
                                        .bind(ctx.now)
                                        .execute(&mut **tx)
                                        .await
                                        .map_err(ApiError::internal)?;
                                    }
                                    None => {
                                        failed += 1;
                                        sqlx::query(
                                            "UPDATE ai_operation_item SET state = 'failed', reason = '执行前原单版本变化', row_version = row_version + 1, updated_at = $2 WHERE id = $1",
                                        )
                                        .bind(iid)
                                        .bind(ctx.now)
                                        .execute(&mut **tx)
                                        .await
                                        .map_err(ApiError::internal)?;
                                    }
                                }
                            }
                            let final_state = if failed == 0 {
                                "success"
                            } else if failed == plan.len() {
                                "failed"
                            } else {
                                "partial"
                            };
                            sqlx::query(
                                "UPDATE ai_operation SET state = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
                            )
                            .bind(object_id)
                            .bind(final_state)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                            audit(
                                tx,
                                ctx,
                                "ai_operation.execute",
                                "ai_operation",
                                Some(object_id),
                                Some(json!({"state": "reviewing"})),
                                Some(json!({"state": final_state, "action_code": "sm1214-1-a04"})),
                            )
                            .await?;
                            business_ref = Some(format!("ai_operation:{object_id}"));
                            Ok(())
                        }
                    }
                }
            }
        }
        _ => Err(ExecFailure::Unknown(
            "EXECUTOR_NOT_REGISTERED",
            format!("执行命令 {command} 未注册处理器，结果未知"),
        )),
    };
    match result {
        Ok(()) => {
            if consumed_at.is_none() {
                hope_iam::binding::mark_consumed(
                    tx,
                    instance_id,
                    ctx.principal.account_id,
                    ctx.now,
                    "10_013_STATE",
                )
                .await?;
            }
            let _ = number;
            set_execution_outcome(
                tx,
                ctx,
                execution_id,
                ExecOutcome {
                    state_before: &state,
                    next_state: "success",
                    attempts: next_attempts,
                    last_error: None,
                    business_ref: business_ref.as_deref(),
                },
            )
            .await?;
            Ok("success")
        }
        Err(ExecFailure::Failed(code, msg)) => {
            let err_text = format!("{code}: {msg}");
            set_execution_outcome(
                tx,
                ctx,
                execution_id,
                ExecOutcome {
                    state_before: &state,
                    next_state: "failed",
                    attempts: next_attempts,
                    last_error: Some(&err_text),
                    business_ref: None,
                },
            )
            .await?;
            Ok("failed")
        }
        Err(ExecFailure::Unknown(code, msg)) => {
            let err_text = format!("{code}: {msg}");
            set_execution_outcome(
                tx,
                ctx,
                execution_id,
                ExecOutcome {
                    state_before: &state,
                    next_state: "unknown",
                    attempts: next_attempts,
                    last_error: Some(&err_text),
                    business_ref: None,
                },
            )
            .await?;
            Ok("unknown")
        }
    }
}

/// API-10-006 提交审批
pub async fn submit(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &SubmitReq,
) -> AppResult<Value> {
    let (resource, canonical_action) = canonical_resource_action(&req.resource, &req.action)?;
    let Some((version_id, _template_id, _owner)) =
        find_published_version(tx, resource, canonical_action, ctx.now).await?
    else {
        return Err(err(422, "10_005_NO_TEMPLATE", "无匹配的已发布流程版本"));
    };
    if let Some(cur) = business_row_version(tx, resource, req.object_id).await?
        && cur != req.source_version
    {
        return Err(err(409, "10_006_SOURCE_CHANGED", "原单已变更，请重新提交"));
    }
    let dup: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM wf_instance WHERE resource = $1 AND object_id = $2 AND source_version = $3 AND action = $4 AND state IN ('processing','return','paused') LIMIT 1",
    )
    .bind(resource)
    .bind(req.object_id)
    .bind(req.source_version)
    .bind(canonical_action)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup.is_some() {
        return Err(err(
            409,
            "10_006_APPROVAL_DUP",
            "同一原单版本动作存在在途审批",
        ));
    }
    let Some(snapshot) = hope_iam::binding::snapshot_for(tx, resource, req.object_id).await? else {
        return Err(err(
            422,
            "10_006_SOURCE_CHANGED",
            "原单不存在或无法生成审批快照",
        ));
    };
    let mut merged = snapshot;
    if let Some(obj) = merged.as_object_mut() {
        obj.insert("form".into(), req.form.clone());
        obj.insert(
            "file_ids".into(),
            json!(req.file_ids.clone().unwrap_or_default()),
        );
    }
    let applicant_employee = employee_of_account(tx, ctx.principal.account_id).await?;
    let dept_id = match applicant_employee {
        Some(e) => dept_of_employee(tx, e, ctx.now).await?,
        None => None,
    };
    let number = format!(
        "WF-{}",
        Uuid::now_v7().simple().to_string()[..16].to_uppercase()
    );
    let instance_id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_instance (number, version_id, resource, object_id, source_version, action, applicant_id, dept_id, prior_id, state, form_snapshot, submitted_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'draft',$10,$11,$11,$11) RETURNING id",
    )
    .bind(&number)
    .bind(version_id)
    .bind(resource)
    .bind(req.object_id)
    .bind(req.source_version)
    .bind(canonical_action)
    .bind(ctx.principal.account_id)
    .bind(dept_id)
    .bind(req.prior_id)
    .bind(&merged)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(|e| {
        if e.to_string().contains("uq_wf_instance_04") {
            err(409, "10_006_APPROVAL_DUP", "同一原单版本动作存在在途审批")
        } else {
            ApiError::internal(e)
        }
    })?;
    // A01 draft -> processing
    sqlx::query("UPDATE wf_instance SET state = 'processing', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
        .bind(instance_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    insert_action(
        tx,
        ctx,
        instance_id,
        ActionLinks {
            task_id: None,
            next_employee_id: None,
        },
        "sm1006-1-a01",
        None,
        json!({"state": "processing"}),
    )
    .await?;
    // 从开始节点推进到首个审批节点
    let start: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, kind FROM wf_node WHERE version_id = $1 AND kind = 'start' ORDER BY created_at LIMIT 1",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((start_id, _)) = start else {
        return Err(err(422, "10_002_GRAPH_INVALID", "流程版本缺少开始节点"));
    };
    let mut state = "processing".to_string();
    if let Some(first_node_id) = next_node_id(tx, version_id, start_id, &merged).await? {
        let first_node = node_by_id(tx, first_node_id).await?;
        if first_node.2 == "end" {
            let _execs = finalize_approved(tx, ctx, instance_id, ctx.principal.account_id).await?;
            state = "approved".to_string();
        } else {
            let dispatched =
                dispatch_node(tx, ctx, instance_id, first_node_id, 1, applicant_employee).await?;
            if dispatched.is_none() {
                // A04 processing -> paused：无人可审挂起
                sqlx::query("UPDATE wf_instance SET state = 'paused', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                    .bind(instance_id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                sqlx::query("INSERT INTO wf_pause (instance_id, kind, reason, starts_at, created_at, updated_at) VALUES ($1,'no_approver',$2,$3,$3,$3)")
                    .bind(instance_id)
                    .bind("节点无可用审批人（含自审回避）")
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                state = "paused".to_string();
            }
        }
    } else {
        let _execs = finalize_approved(tx, ctx, instance_id, ctx.principal.account_id).await?;
        state = "approved".to_string();
    }
    // 附件
    for fid in req.file_ids.clone().unwrap_or_default() {
        sqlx::query("INSERT INTO wf_attachment (instance_id, file_id, field_code, access_spec, created_at, updated_at) VALUES ($1,$2,'evidence','{}'::jsonb,$3,$3)")
            .bind(instance_id)
            .bind(fid)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    let history_id = audit(
        tx,
        ctx,
        "wf_instance.submit",
        "wf_instance",
        Some(instance_id),
        None,
        Some(json!({"number": number, "resource": resource, "action": canonical_action, "state": state})),
    )
    .await?;
    Ok(
        json!({"instance_id": instance_id, "id": instance_id, "number": number, "state": state, "row_version": 2, "history_id": history_id}),
    )
}

/// API-10-007 审批决定
pub async fn decide(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    task_id: Uuid,
    req: &DecideReq,
    expected: i64,
) -> AppResult<Value> {
    let task: Option<(Uuid, Uuid, Uuid, Option<Uuid>, String, i64)> = sqlx::query_as(
        "SELECT step_id, principal_id, assignee_id, delegation_id, state, row_version FROM wf_task WHERE id = $1 FOR UPDATE",
    )
    .bind(task_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((step_id, _principal_id, assignee_id, delegation_id, task_state, task_rv)) = task
    else {
        return Err(ApiError::not_found());
    };
    if task_state != "pending" {
        return Err(err(409, "10_007_TASK_DECIDED", "任务已办理或已失效"));
    }
    let me_emp = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("缺少有效员工任职"))?;
    if me_emp != assignee_id {
        return Err(ApiError::forbidden("非当前任务办理人"));
    }
    require_version(expected, task_rv)?;
    let step: Option<(Uuid, i32, Uuid)> = sqlx::query_as(
        "SELECT instance_id, round_no, node_id FROM wf_step WHERE id = $1 FOR UPDATE",
    )
    .bind(step_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((instance_id, round_no, node_id)) = step else {
        return Err(ApiError::not_found());
    };
    let inst: Option<(String, Uuid, Uuid, i64, String, Value, String)> = sqlx::query_as(
        "SELECT resource, object_id, version_id, source_version, action, form_snapshot, state FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(instance_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((resource, object_id, version_id, _source_version, action, snapshot, inst_state)) =
        inst
    else {
        return Err(ApiError::not_found());
    };
    if inst_state != "processing" {
        return Err(err(422, "10_007_STATE", "实例当前状态不可办理"));
    }
    // 办理前逐字段核对业务行快照，防止批 100 执行 99999
    let spec = hope_iam::binding::spec_for(&resource, &action)
        .ok_or_else(|| err(422, "10_006_ACTION_NOT_REGISTERED", "审批绑定不在白名单"))?;
    if !spec.required_snapshot_fields.is_empty() {
        let Some(current) =
            hope_iam::binding::snapshot_for(tx, spec.binding_resource, object_id).await?
        else {
            return Err(err(409, "10_007_SOURCE_STALE", "原单不存在或无法核对快照"));
        };
        hope_iam::binding::compare_snapshot_fields(
            &snapshot,
            &current,
            spec.required_snapshot_fields,
        )
        .map_err(|msg| err(409, "10_007_SOURCE_STALE", &msg))?;
    }
    // 委托实时复核：撤销或到期即拒绝
    if let Some(did) = delegation_id {
        let deleg: Option<DelegationRow> = sqlx::query_as(
            "SELECT starts_at, ends_at, revoked_at, scope FROM wf_delegation WHERE id = $1",
        )
        .bind(did)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let Some((starts_at, ends_at, revoked_at, scope)) = deleg else {
            return Err(err(409, "10_007_DELEGATE", "委托不存在"));
        };
        let validity = defs::delegation_validity(revoked_at, starts_at, ends_at, ctx.now);
        if validity != "active" {
            return Err(err(409, "10_007_DELEGATE", "委托已失效或被撤销"));
        }
        let resources_ok = scope
            .get("resources")
            .and_then(Value::as_array)
            .is_none_or(|a| a.iter().any(|v| v.as_str() == Some(resource.as_str())));
        if !resources_ok {
            return Err(err(409, "10_007_DELEGATE", "委托范围不包含该业务类型"));
        }
    }
    // 禁止自审：同账号 + 同自然人（employee_id）
    let applicant_id: Uuid =
        sqlx::query_scalar("SELECT applicant_id FROM wf_instance WHERE id = $1")
            .bind(instance_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let applicant_emp = employee_of_account(tx, applicant_id).await?;
    if applicant_id == ctx.principal.account_id || applicant_emp == Some(me_emp) {
        return Err(err(409, "10_007_SELF_REVIEW", "申请人不得审批本人事项"));
    }
    let decision = req.decision.as_str();
    if defs::charge_decision_code(decision).is_none() {
        return Err(ApiError::invalid_field(
            "decision",
            "decision 仅支持 approve/reject/return",
        ));
    }
    let opinion = req.opinion.as_deref().unwrap_or("").trim().to_string();
    if matches!(decision, "reject" | "return") && opinion.is_empty() {
        return Err(ApiError::invalid_field("opinion", "驳回或退补必须填写意见"));
    }
    if opinion.chars().count() > 1000 {
        return Err(ApiError::invalid_field("opinion", "意见不超过 1000 字"));
    }
    // 标记任务完成（条件更新原版本，防并发覆盖）
    let updated_task = sqlx::query(
        "UPDATE wf_task SET state = 'done', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3",
    )
    .bind(task_id)
    .bind(ctx.now)
    .bind(expected)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if updated_task.rows_affected() == 0 {
        return Err(stale_version(task_rv));
    }
    // 记录审批轨迹
    let action_code = match decision {
        "approve" => "sm1006-1-a06",
        "reject" => "sm1006-1-a07",
        _ => "sm1006-1-a02",
    };
    insert_action(
        tx,
        ctx,
        instance_id,
        ActionLinks {
            task_id: Some(task_id),
            next_employee_id: None,
        },
        action_code,
        Some(&opinion),
        json!({"decision": decision}),
    )
    .await?;
    for fid in req.file_ids.clone().unwrap_or_default() {
        sqlx::query("INSERT INTO wf_attachment (instance_id, file_id, field_code, access_spec, created_at, updated_at) VALUES ($1,$2,'decision','{}'::jsonb,$3,$3)")
            .bind(instance_id)
            .bind(fid)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    }
    let mut execution_ids = Vec::new();
    match decision {
        "return" => {
            // 关闭本轮未决任务与步骤
            sqlx::query("UPDATE wf_task SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE step_id = $1 AND state = 'pending'")
                .bind(step_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE wf_step SET state = 'pending', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                .bind(step_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE wf_instance SET state = 'return', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                .bind(instance_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("INSERT INTO wf_pause (instance_id, step_id, kind, reason, starts_at, created_at, updated_at) VALUES ($1,$2,'supplement',$3,$4,$4,$4)")
                .bind(instance_id)
                .bind(step_id)
                .bind(if opinion.is_empty() { "退补" } else { &opinion })
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            audit(
                tx,
                ctx,
                "wf_instance.sm1006-1-a02",
                "wf_instance",
                Some(instance_id),
                Some(json!({"state": "processing"})),
                Some(json!({"state": "return"})),
            )
            .await?;
            if resource == "kb_revision" {
                let updated = sqlx::query(
                    "UPDATE kb_revision SET state = 'returned', updated_at = $3, row_version = row_version + 1 WHERE id = $1 AND state = 'reviewing' AND approval_id = $2",
                )
                .bind(object_id)
                .bind(instance_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if updated.rows_affected() > 0 {
                    audit(
                        tx,
                        ctx,
                        "kb_revision.sm1104-1-a03",
                        "kb_revision",
                        Some(object_id),
                        Some(json!({"state": "reviewing"})),
                        Some(json!({"state": "returned", "approval_id": instance_id, "reason": opinion})),
                    )
                    .await?;
                }
            }
            Ok(
                json!({"instance_id": instance_id, "state": "return", "execution_ids": execution_ids}),
            )
        }
        "reject" => {
            sqlx::query("UPDATE wf_task SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE step_id = $1 AND state = 'pending'")
                .bind(step_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE wf_step SET state = 'rejected', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                .bind(step_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE wf_task SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE state = 'pending' AND step_id IN (SELECT id FROM wf_step WHERE instance_id = $1 AND id <> $3)")
                .bind(instance_id)
                .bind(ctx.now)
                .bind(step_id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE wf_step SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND state IN ('pending','processing') AND id <> $3")
                .bind(instance_id)
                .bind(ctx.now)
                .bind(step_id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE wf_instance SET state = 'rejected', decided_by = $2, decided_at = $3, ended_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1")
                .bind(instance_id)
                .bind(ctx.principal.account_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("UPDATE desk_todo SET status = 'done', updated_at = $2 WHERE object_type = 'wf_instance' AND object_id = $1 AND status = 'open'")
                .bind(instance_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            audit(
                tx,
                ctx,
                "wf_instance.sm1006-1-a07",
                "wf_instance",
                Some(instance_id),
                Some(json!({"state": "processing"})),
                Some(json!({"state": "rejected", "opinion": opinion})),
            )
            .await?;
            if resource == "kb_revision" {
                let updated = sqlx::query(
                    "UPDATE kb_revision SET state = 'returned', updated_at = $3, row_version = row_version + 1 WHERE id = $1 AND state = 'reviewing' AND approval_id = $2",
                )
                .bind(object_id)
                .bind(instance_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                if updated.rows_affected() > 0 {
                    audit(
                        tx,
                        ctx,
                        "kb_revision.sm1104-1-a03",
                        "kb_revision",
                        Some(object_id),
                        Some(json!({"state": "reviewing"})),
                        Some(json!({"state": "returned", "approval_id": instance_id, "reason": opinion})),
                    )
                    .await?;
                }
            }
            Ok(
                json!({"instance_id": instance_id, "state": "rejected", "execution_ids": execution_ids}),
            )
        }
        _ => {
            // 同意：按节点会签/或签规则推进
            let node = node_by_id(tx, node_id).await?;
            let vote_mode = node.3.clone().unwrap_or_else(|| "all".to_string());
            if vote_mode == "any" {
                sqlx::query("UPDATE wf_task SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE step_id = $1 AND state = 'pending'")
                    .bind(step_id)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            }
            let remaining: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM wf_task WHERE step_id = $1 AND state = 'pending'",
            )
            .bind(step_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if remaining > 0 {
                return Ok(
                    json!({"instance_id": instance_id, "state": "processing", "execution_ids": execution_ids}),
                );
            }
            if vote_mode == "sequential" {
                // 串签：前序候选人同意后仅激活下一位候选人，队列耗尽才推进节点
                let branches: Option<Value> =
                    sqlx::query_scalar("SELECT required_branches FROM wf_step WHERE id = $1")
                        .bind(step_id)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                if let Some(obj) = branches.as_ref().and_then(Value::as_object) {
                    let queue = obj
                        .get("queue")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let start_next = obj.get("next").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let mut next_idx = start_next;
                    while next_idx < queue.len() {
                        let assignee = queue[next_idx]
                            .get("assignee")
                            .and_then(Value::as_str)
                            .and_then(|s| Uuid::parse_str(s).ok());
                        let delegation_id = queue[next_idx]
                            .get("delegation_id")
                            .and_then(Value::as_str)
                            .and_then(|s| Uuid::parse_str(s).ok());
                        next_idx += 1;
                        let Some(assignee) = assignee else { continue };
                        if !employee_active(tx, assignee).await? {
                            continue;
                        }
                        insert_task_for_candidate(
                            tx,
                            ctx,
                            instance_id,
                            step_id,
                            &node,
                            assignee,
                            delegation_id,
                        )
                        .await?;
                        sqlx::query(
                            "UPDATE wf_step SET required_branches = jsonb_set(COALESCE(required_branches, '{}'::jsonb), '{next}', to_jsonb($2::int)), updated_at = $3 WHERE id = $1",
                        )
                        .bind(step_id)
                        .bind(next_idx as i32)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                        return Ok(
                            json!({"instance_id": instance_id, "state": "processing", "execution_ids": execution_ids}),
                        );
                    }
                    if next_idx > start_next {
                        sqlx::query(
                            "UPDATE wf_step SET required_branches = jsonb_set(COALESCE(required_branches, '{}'::jsonb), '{next}', to_jsonb($2::int)), updated_at = $3 WHERE id = $1",
                        )
                        .bind(step_id)
                        .bind(next_idx as i32)
                        .bind(ctx.now)
                        .execute(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                    }
                }
            }
            sqlx::query("UPDATE wf_step SET state = 'approved', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                .bind(step_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            let next = next_node_id(tx, version_id, node_id, &snapshot).await?;
            let mut final_state = "processing".to_string();
            if let Some(next_id) = next {
                let next_node = node_by_id(tx, next_id).await?;
                if next_node.2 == "end" {
                    execution_ids = finalize_approved(tx, ctx, instance_id, applicant_id).await?;
                    final_state = "approved".to_string();
                } else {
                    let applicant_emp = employee_of_account(tx, applicant_id).await?;
                    let dispatched =
                        dispatch_node(tx, ctx, instance_id, next_id, round_no, applicant_emp)
                            .await?;
                    if dispatched.is_none() {
                        sqlx::query("UPDATE wf_instance SET state = 'paused', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                            .bind(instance_id)
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                        sqlx::query("INSERT INTO wf_pause (instance_id, kind, reason, starts_at, created_at, updated_at) VALUES ($1,'no_approver',$2,$3,$3,$3)")
                            .bind(instance_id)
                            .bind("下一节点无可用审批人（含自审回避）")
                            .bind(ctx.now)
                            .execute(&mut **tx)
                            .await
                            .map_err(ApiError::internal)?;
                        final_state = "paused".to_string();
                    }
                }
            } else {
                execution_ids = finalize_approved(tx, ctx, instance_id, applicant_id).await?;
                final_state = "approved".to_string();
            }
            let history_id = audit(
                tx,
                ctx,
                "wf_task.decide",
                "wf_task",
                Some(task_id),
                Some(json!({"state": "pending"})),
                Some(
                    json!({"decision": "approve", "instance_state": final_state, "action": action}),
                ),
            )
            .await?;
            Ok(
                json!({"instance_id": instance_id, "state": final_state, "execution_ids": execution_ids, "history_id": history_id}),
            )
        }
    }
}

/// API-10-008 转交或加签
pub async fn route_task(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    task_id: Uuid,
    req: &RouteReq,
    expected: i64,
) -> AppResult<Value> {
    require_text("reason", &req.reason, 1, 300)?;
    if !matches!(req.mode.as_str(), "transfer" | "add_sign") {
        return Err(err(
            422,
            "10_008_ROUTE_INVALID",
            "mode 仅支持 transfer/add_sign",
        ));
    }
    let task: Option<(Uuid, Uuid, Uuid, Option<Uuid>, String, i64)> = sqlx::query_as(
        "SELECT step_id, principal_id, assignee_id, delegation_id, state, row_version FROM wf_task WHERE id = $1 FOR UPDATE",
    )
    .bind(task_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((step_id, principal_id, assignee_id, _delegation_id, state, task_rv)) = task else {
        return Err(ApiError::not_found());
    };
    if state != "pending" {
        return Err(err(422, "10_008_STATE", "任务已办理或已失效"));
    }
    let me_emp = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("缺少有效员工任职"))?;
    if me_emp != assignee_id {
        return Err(ApiError::forbidden("非当前任务办理人"));
    }
    require_version(expected, task_rv)?;
    if !employee_active(tx, req.employee_id).await? {
        return Err(err(422, "10_008_ROUTE_INVALID", "目标人员不可承接"));
    }
    if req.employee_id == assignee_id || req.employee_id == principal_id {
        return Err(err(
            422,
            "10_008_ROUTE_INVALID",
            "目标人员不得为当前办理人本人",
        ));
    }
    let instance_id: Uuid = sqlx::query_scalar("SELECT instance_id FROM wf_step WHERE id = $1")
        .bind(step_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let applicant_id: Uuid =
        sqlx::query_scalar("SELECT applicant_id FROM wf_instance WHERE id = $1")
            .bind(instance_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if employee_of_account(tx, applicant_id).await? == Some(req.employee_id) {
        return Err(err(
            422,
            "10_008_ROUTE_INVALID",
            "不得转交或加签给申请人本人",
        ));
    }
    let new_task_id: Uuid = if req.mode == "transfer" {
        let moved = sqlx::query(
            "UPDATE wf_task SET state = 'transferred', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3",
        )
        .bind(task_id)
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if moved.rows_affected() == 0 {
            return Err(stale_version(task_rv));
        }
        sqlx::query_scalar(
            "INSERT INTO wf_task (step_id, principal_id, assignee_id, prior_id, kind, selection, state, assigned_at, created_at, updated_at) VALUES ($1,$2,$3,$4,'vote','{}'::jsonb,'pending',$5,$5,$5) RETURNING id",
        )
        .bind(step_id)
        .bind(req.employee_id)
        .bind(req.employee_id)
        .bind(task_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        sqlx::query_scalar(
            "INSERT INTO wf_task (step_id, principal_id, assignee_id, prior_id, kind, selection, state, assigned_at, created_at, updated_at) VALUES ($1,$2,$3,$4,'add_sign','{}'::jsonb,'pending',$5,$5,$5) RETURNING id",
        )
        .bind(step_id)
        .bind(req.employee_id)
        .bind(req.employee_id)
        .bind(task_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    };
    insert_action(
        tx,
        ctx,
        instance_id,
        ActionLinks {
            task_id: Some(task_id),
            next_employee_id: Some(req.employee_id),
        },
        if req.mode == "transfer" {
            "sm1009-1-a02"
        } else {
            "add_sign"
        },
        Some(req.reason.trim()),
        json!({"mode": req.mode, "employee_id": req.employee_id, "new_task_id": new_task_id}),
    )
    .await?;
    let history_id = audit(
        tx,
        ctx,
        "wf_task.route",
        "wf_task",
        Some(task_id),
        Some(json!({"state": "pending"})),
        Some(json!({"mode": req.mode, "new_task_id": new_task_id, "reason": req.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"task_id": new_task_id, "id": new_task_id, "row_version": 1, "history_id": history_id}),
    )
}

/// API-10-009 设定限时委托
pub async fn create_delegation(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &DelegationReq,
) -> AppResult<Value> {
    if req.starts_at >= req.ends_at {
        return Err(ApiError::invalid_field("ends_at", "截止时间须晚于开始时间"));
    }
    let from_id = ctx
        .principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("缺少有效员工任职"))?;
    if req.to_id == from_id {
        return Err(err(422, "10_009_DELEGATION_CHAIN", "不得向本人委托"));
    }
    if !employee_active(tx, from_id).await? || !employee_active(tx, req.to_id).await? {
        return Err(err(
            422,
            "10_009_DELEGATION_CHAIN",
            "委托人或受托人非在职有效员工",
        ));
    }
    // 禁止转委托与重复有效委托：同一员工同一时刻仅一条有效委托，且不得形成 A→B→C 委托链
    let chain: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM wf_delegation WHERE revoked_at IS NULL AND ends_at > $3 AND (from_id = $1 OR to_id = $1 OR from_id = $2)",
    )
    .bind(from_id)
    .bind(req.to_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if chain > 0 {
        return Err(err(
            422,
            "10_009_DELEGATION_CHAIN",
            "已存在有效委托或形成转委托链",
        ));
    }
    let max_amount = match &req.max_amount {
        Some(v) => {
            let d: bigdecimal::BigDecimal = v
                .parse()
                .map_err(|_| ApiError::invalid_field("max_amount", "金额格式非法"))?;
            if d < 0 {
                return Err(ApiError::invalid_field("max_amount", "金额上限不得为负"));
            }
            Some(d)
        }
        None => None,
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO wf_delegation (from_id, to_id, scope, max_amount, starts_at, ends_at, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$7) RETURNING id",
    )
    .bind(from_id)
    .bind(req.to_id)
    .bind(&req.scope)
    .bind(max_amount)
    .bind(req.starts_at)
    .bind(req.ends_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = audit(tx, ctx, "wf_delegation.create", "wf_delegation", Some(id), None, Some(json!({"from_id": from_id, "to_id": req.to_id, "scope": req.scope, "max_amount": req.max_amount}))).await?;
    Ok(json!({"delegation_id": id, "id": id, "row_version": 1, "history_id": history_id}))
}

/// API-10-053 撤销限时委托（补口，同源路由 A03/A04）
pub async fn revoke_delegation(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &ReasonReq,
    expected: i64,
) -> AppResult<Value> {
    require_text("reason", &req.reason, 1, 500)?;
    let row: Option<DelegationRecordRow> = sqlx::query_as(
        "SELECT from_id, to_id, starts_at, ends_at, revoked_at, row_version FROM wf_delegation WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((from_id, _to_id, starts_at, ends_at, revoked_at, rv)) = row else {
        return Err(err(404, "10_053_HIDDEN", "委托不存在或无权查看"));
    };
    let is_owner = ctx.principal.employee_id == Some(from_id);
    if !is_owner {
        // 非本人须具备流程管理员宽权限；否则按不存在处理
        let wide: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM iam_rule r WHERE r.effect = 'allow' AND r.resource = 'wf_delegation' AND r.action IN ('sm1008-1-a03','*') AND r.scope_kind = 'all_authorized' AND r.starts_at <= $2 AND (r.ends_at IS NULL OR r.ends_at > $2) AND (r.role_id IN (SELECT role_id FROM iam_binding WHERE account_id = $1 AND revoked_at IS NULL AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)) OR r.account_id = $1))",
        )
        .bind(ctx.principal.account_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !wide {
            return Err(err(404, "10_053_HIDDEN", "委托不存在或无权查看"));
        }
    }
    let validity = defs::delegation_validity(revoked_at, starts_at, ends_at, ctx.now);
    if !matches!(validity, "planned" | "active") {
        return Err(err(422, "10_053_STATE", "委托已撤销或已到期，不可撤销"));
    }
    let action_code = if validity == "planned" {
        "sm1008-1-a03"
    } else {
        "sm1008-1-a04"
    };
    require_version(expected, rv)?;
    let new_rv = rv + 1;
    let updated = sqlx::query(
        "UPDATE wf_delegation SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3",
    )
    .bind(id)
    .bind(ctx.now)
    .bind(expected)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if updated.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    let history_id = audit(
        tx,
        ctx,
        &format!("wf_delegation.{action_code}"),
        "wf_delegation",
        Some(id),
        Some(json!({"validity": validity, "row_version": rv})),
        Some(json!({"validity": "revoked", "revoked_at": ctx.now, "reason": req.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "revoked_at": ctx.now, "row_version": new_rv, "action_code": action_code, "validity": "revoked", "history_id": history_id}),
    )
}

/// API-10-010 申请人撤回
pub async fn withdraw(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &ReasonReq,
    expected: i64,
) -> AppResult<Value> {
    require_text("reason", &req.reason, 1, 300)?;
    let row: Option<(Uuid, String, i64)> = sqlx::query_as(
        "SELECT applicant_id, state, row_version FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((applicant_id, state, rv)) = row else {
        return Err(ApiError::not_found());
    };
    if applicant_id != ctx.principal.account_id {
        return Err(ApiError::not_found());
    }
    let action_code = match state.as_str() {
        "processing" => "sm1006-1-a08",
        "return" => "sm1006-1-a09",
        "paused" => "sm1006-1-a10",
        _ => return Err(err(409, "10_010_DECISION_FINAL", "审批已终结，不可撤回")),
    };
    require_version(expected, rv)?;
    let released: i64 = sqlx::query_scalar(
        "WITH inv AS (UPDATE wf_task SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE state = 'pending' AND step_id IN (SELECT id FROM wf_step WHERE instance_id = $1 AND state IN ('pending','processing')) RETURNING 1) SELECT COUNT(*) FROM inv",
    )
    .bind(id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("UPDATE wf_step SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND state IN ('pending','processing')")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    sqlx::query("UPDATE wf_pause SET ends_at = $2, resolved_by = $3, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND ends_at IS NULL")
        .bind(id)
        .bind(ctx.now)
        .bind(ctx.principal.account_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let withdrawn = sqlx::query("UPDATE wf_instance SET state = 'withdrawn', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3")
        .bind(id)
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if withdrawn.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    sqlx::query("UPDATE desk_todo SET status = 'done', updated_at = $2 WHERE object_type = 'wf_instance' AND object_id = $1 AND status = 'open'")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    insert_action(
        tx,
        ctx,
        id,
        ActionLinks {
            task_id: None,
            next_employee_id: None,
        },
        action_code,
        Some(req.reason.trim()),
        json!({"state": "withdrawn"}),
    )
    .await?;
    let history_id = audit(
        tx,
        ctx,
        &format!("wf_instance.{action_code}"),
        "wf_instance",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": "withdrawn", "released": released, "reason": req.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": "withdrawn", "released": released, "row_version": rv + 1, "action_code": action_code, "history_id": history_id}),
    )
}

/// API-10-011 提交补正（关键字段变化须重新申请）
pub async fn supplement(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &SupplementReq,
    expected: i64,
) -> AppResult<Value> {
    let row: Option<SupplementRow> = sqlx::query_as(
        "SELECT applicant_id, state, version_id, resource, object_id, source_version, action, form_snapshot, row_version FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((
        applicant_id,
        state,
        version_id,
        resource,
        object_id,
        source_version,
        action,
        snapshot,
        rv,
    )) = row
    else {
        return Err(ApiError::not_found());
    };
    if applicant_id != ctx.principal.account_id {
        return Err(ApiError::not_found());
    }
    if state != "return" {
        return Err(err(422, "10_011_STATE", "仅退补状态可提交补正"));
    }
    require_version(expected, rv)?;
    let spec = hope_iam::binding::spec_for(&resource, &action)
        .ok_or_else(|| err(422, "10_006_ACTION_NOT_REGISTERED", "审批绑定不在白名单"))?;
    // 关键字段变化须重新申请（金额/主体/账户/权益等）
    if let Some(form) = req.form.as_object() {
        for field in spec.required_snapshot_fields {
            if let Some(new_val) = form.get(*field) {
                let old_val = snapshot.get(*field).cloned().unwrap_or(Value::Null);
                let mut tmp_exp = serde_json::Map::new();
                tmp_exp.insert((*field).to_string(), old_val);
                let mut tmp_act = serde_json::Map::new();
                tmp_act.insert((*field).to_string(), new_val.clone());
                if hope_iam::binding::compare_snapshot_fields(
                    &Value::Object(tmp_exp),
                    &Value::Object(tmp_act),
                    &[*field],
                )
                .is_err()
                {
                    return Err(err(
                        422,
                        "10_011_RESTART_REQUIRED",
                        "关键字段已变化，须重新提交申请",
                    ));
                }
            }
        }
    }
    if let Some(cur) = business_row_version(tx, &resource, object_id).await?
        && cur != source_version
    {
        return Err(err(
            422,
            "10_011_RESTART_REQUIRED",
            "原单已变化，须重新提交申请",
        ));
    }
    // 关闭补正时段
    sqlx::query("UPDATE wf_pause SET ends_at = $2, resolved_by = $3, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND ends_at IS NULL")
        .bind(id)
        .bind(ctx.now)
        .bind(ctx.principal.account_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let round_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(round_no), 0) + 1 FROM wf_step WHERE instance_id = $1",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let last_node: Option<Uuid> = sqlx::query_scalar("SELECT node_id FROM wf_step WHERE instance_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let resumed = sqlx::query("UPDATE wf_instance SET state = 'processing', updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3")
        .bind(id)
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if resumed.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    let applicant_emp = employee_of_account(tx, applicant_id).await?;
    if let Some(node_id) = last_node {
        let dispatched = dispatch_node(tx, ctx, id, node_id, round_no, applicant_emp).await?;
        if dispatched.is_none() {
            sqlx::query("UPDATE wf_instance SET state = 'paused', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                .bind(id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            sqlx::query("INSERT INTO wf_pause (instance_id, kind, reason, starts_at, created_at, updated_at) VALUES ($1,'no_approver','补正后节点无可用审批人',$2,$2,$2)")
                .bind(id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
    }
    let _ = version_id;
    insert_action(
        tx,
        ctx,
        id,
        ActionLinks {
            task_id: None,
            next_employee_id: None,
        },
        "sm1006-1-a03",
        None,
        json!({"round_no": round_no, "form": req.form}),
    )
    .await?;
    let history_id = audit(
        tx,
        ctx,
        "wf_instance.sm1006-1-a03",
        "wf_instance",
        Some(id),
        Some(json!({"state": "return"})),
        Some(json!({"state": "processing", "round_no": round_no})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": "processing", "round_no": round_no, "row_version": rv + 1, "action_code": "sm1006-1-a03", "history_id": history_id}),
    )
}

/// 020 恢复前重验原单仍有效：不存在或已作废/删除/撤回时返回 true。
async fn resume_source_invalid(
    tx: &mut Transaction<'_, Postgres>,
    resource: &str,
    object_id: Uuid,
) -> AppResult<bool> {
    let state: Option<String> = match resource {
        "ct_version" => sqlx::query_scalar("SELECT state FROM ct_version WHERE id = $1")
            .bind(object_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
        "ct_change" => sqlx::query_scalar("SELECT status FROM ct_change WHERE id = $1")
            .bind(object_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
        "svc_charge" => sqlx::query_scalar("SELECT status FROM svc_charge WHERE id = $1")
            .bind(object_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
        "ct_contract" | "svc_ticket" | "fin_period" | "fin_adjustment" | "fin_refund"
        | "fin_allocation" | "fin_bill_request" | "fin_statement" | "crm_quote" | "pm_project"
        | "pm_milestone" | "pm_requirement" | "pm_change" | "pm_deployment" | "pm_acceptance"
        | "sys_setting" | "kb_revision" | "ai_version" | "ai_operation" | "ai_egress"
        | "iam_role" | "iam_binding" | "iam_rule" => {
            let sql = format!("SELECT 1 FROM {resource} WHERE id = $1");
            let exists: Option<i32> = sqlx::query_scalar(&sql)
                .bind(object_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            return Ok(exists.is_none());
        }
        _ => return Ok(false),
    };
    Ok(match resource {
        "ct_version" => matches!(state.as_deref(), None | Some("void") | Some("replaced")),
        "ct_change" => matches!(state.as_deref(), None | Some("withdrawn")),
        "svc_charge" => matches!(state.as_deref(), None | Some("declined")),
        _ => state.is_none(),
    })
}

/// API-10-020 挂起恢复（SM1006-1-A05 paused -> processing）
pub async fn resume_instance(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &ReasonReq,
    expected: i64,
) -> AppResult<Value> {
    let reason = req.reason.trim();
    require_text("reason", reason, 1, 500)?;
    let row: Option<(String, i64, String, Uuid)> = sqlx::query_as(
        "SELECT state, row_version, resource, object_id FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((state, rv, resource, object_id)) = row else {
        return Err(ApiError::not_found());
    };
    if state != "paused" {
        return Err(err(422, "10_020_STATE", "仅挂起状态可恢复"));
    }
    require_version(expected, rv)?;
    // 原单已作废/删除/撤回时不允许恢复，保持 paused
    if resume_source_invalid(tx, &resource, object_id).await? {
        return Err(err(409, "10_020_GUARD", "原单已失效或不存在，无法恢复"));
    }
    let applicant_id: Uuid =
        sqlx::query_scalar("SELECT applicant_id FROM wf_instance WHERE id = $1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    sqlx::query("UPDATE wf_pause SET ends_at = $2, resolved_by = $3, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND ends_at IS NULL")
        .bind(id)
        .bind(ctx.now)
        .bind(ctx.principal.account_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let resumed = sqlx::query("UPDATE wf_instance SET state = 'processing', updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3")
        .bind(id)
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if resumed.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    let round_no: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(round_no), 0) + 1 FROM wf_step WHERE instance_id = $1",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 已有在办待办（如版本紧急暂停）直接恢复，不重复派单；无人可审挂起则重新派发
    let pending_tasks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.state = 'pending' AND s.state IN ('pending','processing')",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let node_id: Option<Uuid> = sqlx::query_scalar("SELECT node_id FROM wf_step WHERE instance_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let applicant_emp = employee_of_account(tx, applicant_id).await?;
    if pending_tasks == 0
        && let Some(nid) = node_id
    {
        let dispatched = dispatch_node(tx, ctx, id, nid, round_no, applicant_emp).await?;
        if dispatched.is_none() {
            sqlx::query("UPDATE wf_instance SET state = 'paused', updated_at = $2, row_version = row_version + 1 WHERE id = $1")
                .bind(id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            return Err(err(409, "10_020_GUARD", "节点仍无可用审批人，无法恢复"));
        }
    }
    insert_action(
        tx,
        ctx,
        id,
        ActionLinks {
            task_id: None,
            next_employee_id: None,
        },
        "sm1006-1-a05",
        Some(reason),
        json!({"state": "processing", "reason": reason}),
    )
    .await?;
    let history_id = audit(
        tx,
        ctx,
        "wf_instance.sm1006-1-a05",
        "wf_instance",
        Some(id),
        Some(json!({"state": "paused"})),
        Some(json!({"state": "processing", "reason": reason})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": "processing", "row_version": rv + 1, "action_code": "sm1006-1-a05", "history_id": history_id}),
    )
}

/// API-10-021 终止实例（SM1006-1-A11/A12/A13 同源路由）
pub async fn terminate_instance(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &ReasonReq,
    expected: i64,
) -> AppResult<Value> {
    require_text("reason", &req.reason, 1, 500)?;
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT state, row_version FROM wf_instance WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((state, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let action_code = match state.as_str() {
        "processing" => "sm1006-1-a11",
        "return" => "sm1006-1-a12",
        "paused" => "sm1006-1-a13",
        _ => return Err(err(422, "10_021_STATE", "当前状态不可终止")),
    };
    require_version(expected, rv)?;
    sqlx::query("UPDATE wf_task SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE state = 'pending' AND step_id IN (SELECT id FROM wf_step WHERE instance_id = $1 AND state IN ('pending','processing'))")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    sqlx::query("UPDATE wf_step SET state = 'invalid', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND state IN ('pending','processing')")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    sqlx::query("UPDATE wf_pause SET ends_at = $2, resolved_by = $3, updated_at = $2, row_version = row_version + 1 WHERE instance_id = $1 AND ends_at IS NULL")
        .bind(id)
        .bind(ctx.now)
        .bind(ctx.principal.account_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let terminated = sqlx::query("UPDATE wf_instance SET state = 'terminated', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3")
        .bind(id)
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if terminated.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    sqlx::query("UPDATE desk_todo SET status = 'done', updated_at = $2 WHERE object_type = 'wf_instance' AND object_id = $1 AND status = 'open'")
        .bind(id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    insert_action(
        tx,
        ctx,
        id,
        ActionLinks {
            task_id: None,
            next_employee_id: None,
        },
        action_code,
        Some(req.reason.trim()),
        json!({"state": "terminated"}),
    )
    .await?;
    let history_id = audit(
        tx,
        ctx,
        &format!("wf_instance.{action_code}"),
        "wf_instance",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": "terminated", "reason": req.reason.trim()})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": "terminated", "row_version": rv + 1, "action_code": action_code, "history_id": history_id}),
    )
}

/// API-10-015/016 模板启停（SM1001-1 A01/A02）
pub async fn template_action(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
) -> AppResult<Value> {
    let act = action.to_ascii_lowercase();
    let row: Option<(bool, i64)> =
        sqlx::query_as("SELECT active, row_version FROM wf_template WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((active, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let from = if active { "true" } else { "false" };
    let edge = defs::edge(defs::SM1001_EDGES, from, &act).ok_or_else(|| {
        err(
            422,
            &format!(
                "10_0{}_STATE",
                if act.ends_with("a01") { "15" } else { "16" }
            ),
            "当前状态无适用边",
        )
    })?;
    require_version(expected, rv)?;
    let next_active = edge.to == "true";
    let updated = sqlx::query(
        "UPDATE wf_template SET active = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 AND row_version = $4",
    )
    .bind(id)
    .bind(next_active)
    .bind(ctx.now)
    .bind(expected)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if updated.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    let history_id = audit(
        tx,
        ctx,
        &format!("wf_template.{act}"),
        "wf_template",
        Some(id),
        Some(json!({"active": active})),
        Some(json!({"active": next_active})),
    )
    .await?;
    Ok(
        json!({"id": id, "active": next_active, "row_version": rv + 1, "action_code": act, "history_id": history_id}),
    )
}

/// API-10-017/018/019 版本流转（SM1002-1 A02/A03/A04/A05）
/// 018 同源互斥：API 固定尾码 a03 按锁定行状态路由 A03（published→disabled）或 A04（paused→disabled）；
/// a04 作为兼容别名映射至同一权限点 api.10.018。
pub async fn version_action(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    expected: i64,
) -> AppResult<Value> {
    let act = action.to_ascii_lowercase();
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT state, row_version FROM wf_version WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((state, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let state_code = if act == "sm1002-1-a02" {
        "10_017_STATE"
    } else if act == "sm1002-1-a05" {
        "10_019_STATE"
    } else {
        "10_018_STATE"
    };
    let edge = match act.as_str() {
        "sm1002-1-a02" => defs::edge(defs::SM1002_EDGES, &state, "sm1002-1-a02"),
        "sm1002-1-a05" => defs::edge(defs::SM1002_EDGES, &state, "sm1002-1-a05"),
        "sm1002-1-a03" | "sm1002-1-a04" => match state.as_str() {
            "published" => defs::edge(defs::SM1002_EDGES, "published", "sm1002-1-a03"),
            "paused" => defs::edge(defs::SM1002_EDGES, "paused", "sm1002-1-a04"),
            _ => None,
        },
        _ => None,
    }
    .ok_or_else(|| err(422, state_code, "当前状态无适用边"))?;
    if edge.code == "sm1002-1-a01" {
        return Err(err(422, state_code, "发布须走发布接口"));
    }
    require_version(expected, rv)?;
    let updated = sqlx::query(
        "UPDATE wf_version SET state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1 AND row_version = $4",
    )
    .bind(id)
    .bind(edge.to)
    .bind(ctx.now)
    .bind(expected)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if updated.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    if edge.code == "sm1002-1-a02" {
        // 紧急暂停：逐单挂起受影响实例
        let inst_ids: Vec<Uuid> = sqlx::query_scalar(
            "UPDATE wf_instance SET state = 'paused', updated_at = $2, row_version = row_version + 1 WHERE version_id = $1 AND state = 'processing' RETURNING id",
        )
        .bind(id)
        .bind(ctx.now)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        for iid in inst_ids {
            sqlx::query("INSERT INTO wf_pause (instance_id, kind, reason, starts_at, created_at, updated_at) VALUES ($1,'version_paused','流程版本紧急暂停',$2,$2,$2)")
                .bind(iid)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        }
    }
    let history_id = audit(
        tx,
        ctx,
        &format!("wf_version.{}", edge.code),
        "wf_version",
        Some(id),
        Some(json!({"state": state})),
        Some(json!({"state": edge.to, "requested_action": act})),
    )
    .await?;
    Ok(
        json!({"id": id, "state": edge.to, "row_version": rv + 1, "action_code": edge.code, "history_id": history_id}),
    )
}

/// API-10-050 催办（同一实例当前节点轮次 30 分钟冷却；写 sys_event 并通知全部 pending 实际处理人）
pub async fn remind(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &RemindReq,
    expected: i64,
) -> AppResult<Value> {
    let reason = match req.reason.as_deref().map(str::trim) {
        Some(r) if !r.is_empty() => {
            require_text("reason", r, 1, 300)?;
            Some(r)
        }
        _ => None,
    };
    let row: Option<(Uuid, String, i64, String)> = sqlx::query_as(
        "SELECT applicant_id, state, row_version, number FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((applicant_id, state, rv, number)) = row else {
        return Err(ApiError::not_found());
    };
    if applicant_id != ctx.principal.account_id {
        // 仅申请人或流程管理员
        let wide: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM iam_rule r WHERE r.effect = 'allow' AND r.resource = 'wf_instance' AND r.action IN ('remind','*') AND r.scope_kind = 'all_authorized' AND r.starts_at <= $2 AND (r.ends_at IS NULL OR r.ends_at > $2) AND (r.role_id IN (SELECT role_id FROM iam_binding WHERE account_id = $1 AND revoked_at IS NULL AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)) OR r.account_id = $1))",
        )
        .bind(ctx.principal.account_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !wide {
            return Err(ApiError::not_found());
        }
    }
    if !matches!(state.as_str(), "processing" | "paused" | "return") {
        return Err(err(422, "10_050_STATE", "实例已终结，无需催办"));
    }
    require_version(expected, rv)?;
    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.state = 'pending'",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if pending == 0 {
        return Err(err(409, "10_050_NO_PENDING", "当前没有待办可催办"));
    }
    // 当前被催办节点：取仍有 pending 任务的步骤（最新派发优先）
    let current_step: Option<(Uuid, i32)> = sqlx::query_as(
        "SELECT s.id, s.round_no FROM wf_task t JOIN wf_step s ON s.id = t.step_id WHERE s.instance_id = $1 AND t.state = 'pending' GROUP BY s.id, s.round_no ORDER BY MAX(t.created_at) DESC, s.id DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((step_id, round_no)) = current_step else {
        return Err(err(409, "10_050_NO_PENDING", "当前没有待办可催办"));
    };
    // 冷却按 sys_event 的步骤 + 轮次最近催办发生时间核验（30 分钟）
    let last_remind: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT MAX(occurred_at) FROM sys_event WHERE event_code = 'wf.approval.remind' AND object_type = 'wf_step' AND object_id = $1 AND source_revision = $2",
    )
    .bind(step_id)
    .bind(i64::from(round_no))
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let cooldown = chrono::Duration::minutes(30);
    let retry_at = last_remind.map(|t| t + cooldown);
    if let Some(retry_at) = retry_at
        && retry_at > ctx.now
    {
        let secs = (retry_at - ctx.now).num_seconds().max(1);
        return Err(err(429, "10_050_REMIND_LIMIT", "催办冷却中，请稍后再试")
            .with_details(json!({"retry_after_secs": secs, "retry_at": retry_at})));
    }
    // 写入提醒事件（U1: event_key 幂等去重）
    let event_key = format!("wf-remind:{}", ctx.trace_key);
    let inserted_event: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO sys_event (event_key, event_code, object_type, object_id, source_revision, occurred_at, recorded_at, request_id, snapshot, created_at, updated_at) VALUES ($1,'wf.approval.remind','wf_step',$2,$3,$4,$4,$5,$6,$4,$4) ON CONFLICT (event_key) DO NOTHING RETURNING id",
    )
    .bind(&event_key)
    .bind(step_id)
    .bind(i64::from(round_no))
    .bind(ctx.now)
    .bind(ctx.trace_key)
    .bind(json!({"instance_id": id, "pending_task_count": pending}))
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let event_id = match inserted_event {
        Some(eid) => eid,
        None => sqlx::query_scalar("SELECT id FROM sys_event WHERE event_key = $1")
            .bind(&event_key)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?,
    };
    // 站内通知：全部当前 pending 任务的实际处理人（按账号去重，不重复 @ 已办人）
    let notify_targets: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT DISTINCT a.id, s.round_no FROM wf_task t JOIN wf_step s ON s.id = t.step_id JOIN iam_account a ON a.employee_id = t.assignee_id AND a.state = 'active' WHERE s.instance_id = $1 AND t.state = 'pending'",
    )
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let title_base = match reason {
        Some(r) => format!("审批催办 {number}：{r}"),
        None => format!("审批催办 {number}：请及时处理待办"),
    };
    let title: String = title_base.chars().take(180).collect();
    let node_key = format!("wf_remind:{event_id}");
    for (account_id, todo_round) in &notify_targets {
        sqlx::query(
            "INSERT INTO desk_todo (object_type, object_id, node_key, round_no, account_id, title, urgency, status, created_at, updated_at) VALUES ('wf_instance',$1,$2,$3,$4,$5,2,'open',$6,$6) ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING",
        )
        .bind(id)
        .bind(&node_key)
        .bind(*todo_round)
        .bind(*account_id)
        .bind(&title)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let notified = notify_targets.len() as i64;
    let action_id = insert_action(
        tx,
        ctx,
        id,
        ActionLinks {
            task_id: None,
            next_employee_id: None,
        },
        "remind",
        reason,
        json!({"reminded": pending, "step_id": step_id, "round_no": round_no, "event_id": event_id, "notified": notified}),
    )
    .await?;
    let next_retry_at = ctx.now + cooldown;
    let history_id = audit(
        tx,
        ctx,
        "wf_instance.remind",
        "wf_instance",
        Some(id),
        None,
        Some(json!({"reminded": pending, "action_id": action_id, "event_id": event_id, "notified": notified, "reason": reason, "retry_at": next_retry_at})),
    )
    .await?;
    Ok(json!({
        "id": event_id,
        "instance_id": id,
        "reminded": pending,
        "notified": notified,
        "row_version": rv,
        "accepted_at": ctx.now,
        "retry_at": next_retry_at,
        "history_id": history_id,
        "action_id": action_id
    }))
}

enum VerifyOutcome {
    Applied(String),
    NotApplied,
    Conflict(String),
}

/// 按资源类型注册真实结果核实器：读取原单当前业务结果并与审批实例归属比对。
async fn verify_business_result(
    tx: &mut Transaction<'_, Postgres>,
    verifier_spec: &str,
    resource: &str,
    object_id: Uuid,
    instance_id: Uuid,
) -> AppResult<VerifyOutcome> {
    let expected_resource = match verifier_spec {
        "contract_version_verifier" => "ct_version",
        "contract_change_verifier" => "ct_change",
        "ticket_charge_verifier" => "svc_charge",
        _ => return Err(err(422, "10_012_GUARD", "未注册的执行结果核实器")),
    };
    if resource != expected_resource {
        return Err(err(422, "10_012_GUARD", "核实器与审批资源类型不匹配"));
    }
    match verifier_spec {
        "contract_version_verifier" => {
            let row: Option<(String, Option<Uuid>)> =
                sqlx::query_as("SELECT state, approval_id FROM ct_version WHERE id = $1")
                    .bind(object_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            Ok(match row {
                None => VerifyOutcome::Conflict("原单合同版本不存在".into()),
                Some((st, aid)) if st == "locked" => {
                    if aid == Some(instance_id) {
                        VerifyOutcome::Applied(format!("ct_version:{object_id}"))
                    } else {
                        VerifyOutcome::Conflict("原单已由其他审批锁定".into())
                    }
                }
                Some(_) => VerifyOutcome::NotApplied,
            })
        }
        "contract_change_verifier" => {
            let row: Option<(String, Option<Uuid>)> =
                sqlx::query_as("SELECT status, approval_id FROM ct_change WHERE id = $1")
                    .bind(object_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            Ok(match row {
                None => VerifyOutcome::Conflict("原单合同变更不存在".into()),
                Some((st, aid)) if st == "signing" => {
                    if aid == Some(instance_id) {
                        VerifyOutcome::Applied(format!("ct_change:{object_id}"))
                    } else {
                        VerifyOutcome::Conflict("原单变更已由其他审批办理".into())
                    }
                }
                Some(_) => VerifyOutcome::NotApplied,
            })
        }
        "ticket_charge_verifier" => {
            let row: Option<(String, Option<Uuid>)> =
                sqlx::query_as("SELECT status, approval_id FROM svc_charge WHERE id = $1")
                    .bind(object_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            Ok(match row {
                None => VerifyOutcome::Conflict("原单工单商务确认不存在".into()),
                Some((st, aid)) if st == "offered" => {
                    if aid == Some(instance_id) {
                        VerifyOutcome::Applied(format!("svc_charge:{object_id}"))
                    } else {
                        VerifyOutcome::Conflict("原单商务确认已由其他审批办理".into())
                    }
                }
                Some(_) => VerifyOutcome::NotApplied,
            })
        }
        _ => Err(err(422, "10_012_GUARD", "未注册的执行结果核实器")),
    }
}

/// API-10-012 核实执行项（仅 state=unknown；SM1014-1 A04 unknown->success / A06 unknown->failed）
pub async fn verify_execution(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &VerifyReq,
    expected: i64,
) -> AppResult<Value> {
    let row: Option<(Uuid, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT instance_id, state, row_version, business_ref FROM wf_execution WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((instance_id, state, rv, existing_ref)) = row else {
        return Err(ApiError::not_found());
    };
    if state != "unknown" {
        return Err(err(
            422,
            "10_012_STATE",
            "仅结果未知（unknown）的执行项可核实",
        ));
    }
    require_version(expected, rv)?;
    let inst: Option<(String, String, Uuid, String)> =
        sqlx::query_as("SELECT resource, action, object_id, state FROM wf_instance WHERE id = $1")
            .bind(instance_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((resource, action, object_id, inst_state)) = inst else {
        return Err(ApiError::not_found());
    };
    if inst_state != "approved" {
        return Err(err(422, "10_012_STATE", "审批实例未通过，不可核实执行项"));
    }
    let spec = hope_iam::binding::spec_for(&resource, &action)
        .ok_or_else(|| err(422, "10_012_GUARD", "审批绑定不在白名单"))?;
    let Some(verifier_spec) = spec.verifier_spec else {
        return Err(err(
            422,
            "10_012_GUARD",
            "该执行命令未声明核实器，禁止人工直接置成功",
        ));
    };
    let provided_ref = match req.business_ref.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => {
            if s.chars().count() > 120 {
                return Err(ApiError::invalid_field(
                    "business_ref",
                    "业务凭据不超过 120 字",
                ));
            }
            Some(s.to_string())
        }
        _ => None,
    };
    // 校验凭据文件存在且状态 ready，避免不存在/失效凭据触发外键 500
    let file_status: Option<String> =
        sqlx::query_scalar("SELECT status FROM sys_file WHERE id = $1")
            .bind(req.evidence_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    match file_status.as_deref() {
        None => {
            return Err(err(409, "10_012_PROOF_CONFLICT", "凭据文件不存在或无效"));
        }
        Some("ready") => {}
        Some(_) => {
            return Err(err(409, "10_012_PROOF_CONFLICT", "凭据文件状态不可用"));
        }
    }
    if let (Some(old), Some(new_ref)) = (&existing_ref, &provided_ref)
        && !old.is_empty()
        && old != new_ref
    {
        return Err(err(409, "10_012_PROOF_CONFLICT", "凭据与实际办理结果冲突"));
    }
    let outcome =
        verify_business_result(tx, verifier_spec, &resource, object_id, instance_id).await?;
    let (next, final_ref, code) = match outcome {
        VerifyOutcome::Conflict(msg) => {
            return Err(err(409, "10_012_PROOF_CONFLICT", &msg));
        }
        VerifyOutcome::Applied(canonical) => {
            if let Some(p) = &provided_ref
                && p != &canonical
            {
                return Err(err(
                    409,
                    "10_012_PROOF_CONFLICT",
                    "业务凭据与实际办理结果冲突",
                ));
            }
            ("success", Some(canonical), "sm1014-1-a04")
        }
        VerifyOutcome::NotApplied => {
            if provided_ref.is_some() {
                return Err(err(
                    409,
                    "10_012_PROOF_CONFLICT",
                    "业务凭据声称已办但原单尚未办理",
                ));
            }
            ("failed", None, "sm1014-1-a06")
        }
    };
    let updated = sqlx::query("UPDATE wf_execution SET state = $2, evidence_id = $3, business_ref = COALESCE($4, business_ref), completed_at = CASE WHEN $2 = 'success' THEN $5 ELSE completed_at END, updated_at = $5, row_version = row_version + 1 WHERE id = $1 AND row_version = $6")
        .bind(id)
        .bind(next)
        .bind(req.evidence_id)
        .bind(final_ref.as_deref())
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if updated.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    let history_id = audit(
        tx,
        ctx,
        &format!("wf_execution.{code}"),
        "wf_execution",
        Some(id),
        Some(json!({"state": state, "business_ref": existing_ref})),
        Some(json!({"state": next, "evidence_id": req.evidence_id, "business_ref": final_ref})),
    )
    .await?;
    Ok(
        json!({"id": id, "execution_id": id, "state": next, "row_version": rv + 1, "action_code": code, "history_id": history_id}),
    )
}

/// API-10-013 重试审批执行（SM1014-1-A02 failed -> running）
pub async fn retry_execution(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    req: &RetryReq,
    expected: i64,
) -> AppResult<Value> {
    require_text("reason", &req.reason, 1, 300)?;
    let row: Option<(Uuid, String, i64)> = sqlx::query_as(
        "SELECT instance_id, state, row_version FROM wf_execution WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((instance_id, state, rv)) = row else {
        return Err(ApiError::not_found());
    };
    if state == "unknown" {
        return Err(err(422, "10_013_RESULT_UNKNOWN", "执行结果未知，须先核实"));
    }
    if state != "failed" {
        return Err(err(422, "10_013_STATE", "仅明确失败项可重试"));
    }
    require_version(expected, rv)?;
    let inst: Option<(String, Uuid, i64, String, String)> = sqlx::query_as(
        "SELECT resource, object_id, source_version, action, state FROM wf_instance WHERE id = $1",
    )
    .bind(instance_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((resource, object_id, source_version, _action, inst_state)) = inst else {
        return Err(ApiError::not_found());
    };
    if inst_state != "approved" {
        return Err(err(409, "10_013_SOURCE_STALE", "原审批授权已失效"));
    }
    if let Some(cur) = business_row_version(tx, &resource, object_id).await?
        && cur != source_version
    {
        return Err(err(409, "10_013_SOURCE_STALE", "原授权版本已失效"));
    }
    let started = sqlx::query(
        "UPDATE wf_execution SET state = 'running', attempts = attempts + 1, last_error = NULL, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3",
    )
    .bind(id)
    .bind(ctx.now)
    .bind(expected)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if started.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    audit(
        tx,
        ctx,
        "wf_execution.sm1014-1-a02",
        "wf_execution",
        Some(id),
        Some(json!({"state": "failed", "row_version": rv})),
        Some(json!({"state": "running", "reason": req.reason.trim()})),
    )
    .await?;
    let _ = run_execution(tx, ctx, id).await?;
    let (final_state, final_rv): (String, i64) =
        sqlx::query_as("SELECT state, row_version FROM wf_execution WHERE id = $1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    Ok(
        json!({"id": id, "execution_id": id, "state": final_state, "row_version": final_rv, "action_code": "sm1014-1-a02"}),
    )
}

/// API-10-055 抄送标记已读（补口，SM1012-1-A01）
pub async fn mark_cc_read(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    expected: i64,
) -> AppResult<Value> {
    let row: Option<(Uuid, Option<DateTime<Utc>>, i64)> = sqlx::query_as(
        "SELECT recipient_id, read_at, row_version FROM wf_cc WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((recipient_id, read_at, rv)) = row else {
        return Err(err(404, "10_055_HIDDEN", "抄送不存在或无权查看"));
    };
    if recipient_id != ctx.principal.account_id {
        return Err(err(404, "10_055_HIDDEN", "抄送不存在或无权查看"));
    }
    require_version(expected, rv)?;
    if read_at.is_some() {
        // 幂等：不覆盖首次 read_at
        let history_id = audit(
            tx,
            ctx,
            "wf_cc.sm1012-1-a01",
            "wf_cc",
            Some(id),
            None,
            Some(json!({"read_at": read_at, "idempotent": true})),
        )
        .await?;
        return Ok(
            json!({"id": id, "read_at": read_at, "read_state": "read", "row_version": rv, "history_id": history_id}),
        );
    }
    let updated = sqlx::query("UPDATE wf_cc SET read_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3")
        .bind(id)
        .bind(ctx.now)
        .bind(expected)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if updated.rows_affected() == 0 {
        return Err(stale_version(rv));
    }
    let history_id = audit(
        tx,
        ctx,
        "wf_cc.sm1012-1-a01",
        "wf_cc",
        Some(id),
        Some(json!({"read_state": "unread"})),
        Some(json!({"read_state": "read", "read_at": ctx.now})),
    )
    .await?;
    Ok(
        json!({"id": id, "read_at": ctx.now, "read_state": "read", "row_version": rv + 1, "history_id": history_id}),
    )
}

/// API-10-056 按原单查询审批实例（补口）
pub async fn list_by_object(
    pool: &sqlx::PgPool,
    principal: &Principal,
    resource: &str,
    object_id: Uuid,
    cursor: Option<&str>,
    limit: i64,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, bool, Option<String>)> {
    let spec = hope_iam::binding::spec_for(resource, "").or_else(|| {
        hope_iam::binding::APPROVAL_SPECS
            .iter()
            .find(|s| s.binding_resource == resource)
    });
    if spec.is_none() {
        return Err(err(422, "10_056_RESOURCE", "非白名单资源"));
    }
    if !(1..=100).contains(&limit) {
        return Err(err(422, "10_056_FILTER", "limit 须在 1～100"));
    }
    let (before_ts, before_id) = parse_cursor(cursor, "10_056_CURSOR")?;
    // 原单读取权：管理员宽权限或本人为该原单任一审批申请人；否则 404 隐藏
    let wide: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM iam_rule r WHERE r.effect = 'allow' AND r.resource = 'wf_instance' AND r.action IN ('list_by_object','list','read','*') AND r.scope_kind = 'all_authorized' AND r.starts_at <= $2 AND (r.ends_at IS NULL OR r.ends_at > $2) AND (r.role_id IN (SELECT role_id FROM iam_binding WHERE account_id = $1 AND revoked_at IS NULL AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)) OR r.account_id = $1))",
    )
    .bind(principal.account_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(ApiError::internal)?;
    if !wide {
        let own: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM wf_instance WHERE resource = $1 AND object_id = $2 AND applicant_id = $3)",
        )
        .bind(resource)
        .bind(object_id)
        .bind(principal.account_id)
        .fetch_one(pool)
        .await
        .map_err(ApiError::internal)?;
        if !own {
            return Err(ApiError::not_found());
        }
    }
    let rows: Vec<ListByObjectRow> = sqlx::query_as(
        "SELECT id, number, state, action, source_version, applicant_id, submitted_at, ended_at, updated_at, row_version FROM wf_instance WHERE resource = $1 AND object_id = $2 AND ($3::timestamptz IS NULL OR (updated_at, id) < ($3, $4)) ORDER BY updated_at DESC, id DESC LIMIT $5",
    )
    .bind(resource)
    .bind(object_id)
    .bind(before_ts)
    .bind(before_id)
    .bind(limit + 1)
    .fetch_all(pool)
    .await
    .map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    for (
        id,
        number,
        state,
        action,
        source_version,
        applicant_id,
        submitted_at,
        ended_at,
        updated_at,
        rv,
    ) in rows.into_iter().take(limit as usize)
    {
        let applicant_label = applicant_label(pool, applicant_id).await?;
        let steps: Vec<String> = sqlx::query_scalar(
            "SELECT n.name FROM wf_step s JOIN wf_node n ON n.id = s.node_id WHERE s.instance_id = $1 AND s.state IN ('pending','processing') ORDER BY s.created_at",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(ApiError::internal)?;
        items.push(json!({
            "instance_id": id,
            "number": number,
            "state": state,
            "action": action,
            "source_version": source_version,
            "applicant_label": applicant_label,
            "submitted_at": submitted_at,
            "ended_at": ended_at,
            "current_step_names": if wide { json!(steps) } else { json!([]) },
            "updated_at": updated_at,
            "row_version": rv,
        }));
    }
    let next_cursor = if has_more {
        items.last().and_then(|v| {
            let ts = v.get("updated_at")?.as_str()?;
            let id = v.get("instance_id")?.as_str()?;
            Some(format!("{ts}|{id}"))
        })
    } else {
        None
    };
    Ok((items, has_more, next_cursor))
}

pub fn parse_cursor(
    cursor: Option<&str>,
    err_code: &str,
) -> AppResult<(Option<DateTime<Utc>>, Option<Uuid>)> {
    let Some(c) = cursor.filter(|s| !s.trim().is_empty()) else {
        return Ok((None, None));
    };
    if c.len() > 512 {
        return Err(err(400, err_code, "游标非法"));
    }
    let Some((ts, id)) = c.split_once('|') else {
        return Err(err(400, err_code, "游标非法"));
    };
    let ts = DateTime::parse_from_rfc3339(ts)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| err(400, err_code, "游标非法"))?;
    let id = Uuid::parse_str(id).map_err(|_| err(400, err_code, "游标非法"))?;
    Ok((Some(ts), Some(id)))
}

pub async fn applicant_label(pool: &sqlx::PgPool, account_id: Uuid) -> AppResult<String> {
    let name: Option<String> = sqlx::query_scalar(
        "SELECT e.name FROM iam_account a LEFT JOIN org_employee e ON e.id = a.employee_id WHERE a.id = $1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await
    .map_err(ApiError::internal)?
    .flatten();
    Ok(mask_name(name.as_deref().unwrap_or("员工")))
}
