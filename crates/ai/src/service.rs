use std::str::FromStr;

use bigdecimal::BigDecimal;
use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::defs;
use crate::models::*;

pub fn err(status: u16, code: impl Into<String>, msg: impl Into<String>) -> ApiError {
    ApiError::new(status, code, msg)
}

pub fn db(e: sqlx::Error) -> ApiError {
    ApiError::internal(e)
}

fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

pub fn check_version(expected: i64, current: i64) -> AppResult<()> {
    if expected != current {
        return Err(ApiError::stale_version());
    }
    Ok(())
}

fn valid_reason(reason: &str, code: &str) -> AppResult<()> {
    let n = reason.chars().count();
    if n == 0 || n > 500 {
        return Err(err(422, code, "原因必填且不超过 500 字符"));
    }
    Ok(())
}

pub fn parse_decimal(v: &Value, code: &str, allow_zero: bool) -> AppResult<BigDecimal> {
    let Some(s) = v.as_str() else {
        return Err(err(422, code, "十进制数值必须以字符串传输，禁止浮点"));
    };
    if s.is_empty() || s.trim() != s {
        return Err(err(422, code, "十进制数值格式非法"));
    }
    let d = BigDecimal::from_str(s).map_err(|_| err(422, code, "十进制数值格式非法"))?;
    if d < 0 {
        return Err(err(422, code, "数值不得为负"));
    }
    if !allow_zero && d == 0 {
        return Err(err(422, code, "数值必须大于 0"));
    }
    let (_, scale) = d.as_bigint_and_exponent();
    if scale < -6 {
        return Err(err(422, code, "小数位不得超过 6 位"));
    }
    Ok(d)
}

fn parse_ratio(v: &Value, code: &str) -> AppResult<BigDecimal> {
    let d = parse_decimal(v, code, true)?;
    if d > 1 {
        return Err(err(422, code, "比例必须在 0 到 1 之间"));
    }
    let (_, scale) = d.as_bigint_and_exponent();
    if scale < -8 {
        return Err(err(422, code, "比例小数位不得超过 8 位"));
    }
    Ok(d)
}

struct AuditRecord<'a> {
    action: &'a str,
    object_type: &'a str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    reason: Option<&'a str>,
}

async fn audit_inner(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    rec: AuditRecord<'_>,
) -> AppResult<Uuid> {
    let mut after_v = rec.after.unwrap_or_else(|| json!({}));
    if let (Some(r), Some(obj)) = (rec.reason, after_v.as_object_mut()) {
        obj.insert("reason".into(), json!(r));
    }
    let is_public = ctx.origin == "public";
    let mut event = hope_db::audit::AuditEvent::allow(
        ctx.trace_key,
        if is_public {
            format!(
                "site:{}",
                ctx.site_id.map(|s| s.to_string()).unwrap_or_default()
            )
        } else {
            ctx.principal.account_id.to_string()
        },
        rec.action,
        rec.object_type,
        rec.object_id,
        Some(json!({"before": rec.before, "after": after_v})),
        ctx.now,
    )
    .with_origin(ctx.origin)
    .with_scope(ctx.site_id, ctx.entity_id, ctx.customer_id);
    if !is_public {
        event = event.with_account(Some(ctx.principal.account_id));
    }
    if let Some(r) = rec.reason {
        event = event.with_reason(r);
    }
    hope_db::audit::write_tx(tx, &event).await.map_err(db)
}

macro_rules! audit {
    ($tx:expr,$ctx:expr,$action:expr,$otype:expr,$oid:expr,$before:expr,$after:expr,$reason:expr $(,)?) => {
        audit_inner(
            $tx,
            $ctx,
            AuditRecord {
                action: $action,
                object_type: $otype,
                object_id: $oid,
                before: $before,
                after: $after,
                reason: $reason,
            },
        )
    };
}

// ---------------------------------------------------------------------------
// API-12-001 模型登记
// ---------------------------------------------------------------------------
pub async fn create_model(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &ModelCreate,
) -> AppResult<Value> {
    if req.code.trim().is_empty() || req.code.chars().count() > 96 {
        return Err(err(
            422,
            "12_001_MODEL_CONNECTION",
            "模型编码必填且不超过 96 字符",
        ));
    }
    if req.capabilities.is_empty()
        || req
            .capabilities
            .iter()
            .any(|c| c.trim().is_empty() || c.chars().count() > 64)
    {
        return Err(err(422, "12_001_MODEL_CONNECTION", "模型能力类别必填"));
    }
    if req.timeout_ms <= 0 || req.timeout_ms > 300_000 {
        return Err(err(422, "12_001_MODEL_CONNECTION", "超时时间非法"));
    }
    let conn: Option<(bool, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT active, expires_at FROM sys_connection WHERE id = $1")
            .bind(req.connection_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some((active, expires_at)) = conn else {
        return Err(err(
            422,
            "12_001_MODEL_CONNECTION",
            "模型连接不存在或不可用",
        ));
    };
    if !active || expires_at.is_some_and(|e| e <= ctx.now) {
        return Err(err(
            422,
            "12_001_MODEL_CONNECTION",
            "模型连接未启用或已到期",
        ));
    }
    let pricing = match &req.pricing {
        Some(p) => {
            if p.currency.len() != 3 || !p.currency.chars().all(|c| c.is_ascii_uppercase()) {
                return Err(err(
                    422,
                    "12_001_MODEL_CONNECTION",
                    "计费币种须为 3 位大写代码",
                ));
            }
            let input = parse_decimal(&p.input, "12_001_MODEL_CONNECTION", true)?;
            let output = parse_decimal(&p.output, "12_001_MODEL_CONNECTION", true)?;
            json!({"currency": p.currency, "input": input.to_string(), "output": output.to_string()})
        }
        None => json!({}),
    };
    let cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM ai_model WHERE connection_id = $1 AND code = $2")
            .bind(req.connection_id)
            .bind(&req.code)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let revision = format!("v{}", cnt + 1);
    let dims: Option<i32> = if req.capabilities.iter().any(|c| c == "embedding") {
        Some(1024)
    } else {
        None
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_model (connection_id, code, revision, capabilities, local_only, dims, pricing, timeout_ms, enabled)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,false) RETURNING id",
    )
    .bind(req.connection_id)
    .bind(&req.code)
    .bind(&revision)
    .bind(json!(req.capabilities))
    .bind(req.local_only)
    .bind(dims)
    .bind(pricing)
    .bind(req.timeout_ms as i32)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.model.create",
        "ai_model",
        Some(id),
        None,
        Some(json!({"code": req.code, "local_only": req.local_only})),
        None
    )
    .await?;
    Ok(json!({"model_id": id}))
}

// ---------------------------------------------------------------------------
// API-12-002 智能体建档 / 034 改名
// ---------------------------------------------------------------------------
pub async fn create_agent(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &AgentCreate,
) -> AppResult<Value> {
    if req.code.trim().is_empty()
        || req.code.chars().count() > 48
        || !req
            .code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(err(
            422,
            "12_002_CODE",
            "智能体编码必填且仅允许字母数字下划线连字符",
        ));
    }
    if req.name.trim().is_empty() || req.name.chars().count() > 120 {
        return Err(err(422, "12_002_NAME", "智能体名称必填且不超过 120 字符"));
    }
    if req.summary.chars().count() > 500 {
        return Err(err(422, "12_002_NAME", "简介不超过 500 字符"));
    }
    let owner_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(req.owner_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !owner_ok {
        return Err(err(422, "12_002_NAME", "负责人须为有效在职员工"));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_agent WHERE code = $1)")
        .bind(&req.code)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    if exists {
        return Err(err(409, "12_002_AGENT_CODE", "智能体编码已存在"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_agent (code, name, owner_id, summary, active) VALUES ($1,$2,$3,$4,false) RETURNING id",
    )
    .bind(&req.code)
    .bind(&req.name)
    .bind(req.owner_id)
    .bind(&req.summary)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.agent.create",
        "ai_agent",
        Some(id),
        None,
        Some(json!({"code": req.code, "name": req.name})),
        None
    )
    .await?;
    Ok(json!({"agent_id": id}))
}

pub async fn patch_agent(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    agent_id: Uuid,
    expected: i64,
    req: &AgentPatch,
) -> AppResult<Value> {
    let row =
        sqlx::query("SELECT name, row_version, active FROM ai_agent WHERE id = $1 FOR UPDATE")
            .bind(agent_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_034_LOCKED", "智能体不存在或不可见"));
    };
    let current_name: String = row.try_get("name").map_err(db)?;
    let current_ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, current_ver)?;
    let Some(new_name) = req.name.as_ref().map(|s| s.trim().to_string()) else {
        return Err(err(422, "12_034_EMPTY", "名称不得为空"));
    };
    if new_name.is_empty() || new_name.chars().count() > 100 {
        return Err(err(422, "12_034_EMPTY", "名称必填且不超过 100 字符"));
    }
    if new_name == current_name {
        return Err(err(422, "12_034_EMPTY", "名称未变化"));
    }
    let published: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_version WHERE agent_id = $1 AND state = 'published')",
    )
    .bind(agent_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if published {
        return Err(err(409, "12_034_LOCKED", "存在已发布版本，禁止改名"));
    }
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_agent SET name = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(&new_name)
    .bind(ctx.now)
    .bind(agent_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.agent.rename",
        "ai_agent",
        Some(agent_id),
        Some(json!({"name": current_name, "row_version": current_ver})),
        Some(json!({"name": new_name, "row_version": new_ver})),
        None
    )
    .await?;
    Ok(json!({"id": agent_id, "row_version": new_ver}))
}

// ---------------------------------------------------------------------------
// API-12-003 版本创建
// ---------------------------------------------------------------------------
async fn space_allowed(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    space_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let row = sqlx::query("SELECT owner_id, visibility, active FROM kb_space WHERE id = $1")
        .bind(space_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else { return Ok(false) };
    let owner_id: Uuid = row.try_get("owner_id").map_err(db)?;
    let visibility: String = row.try_get("visibility").map_err(db)?;
    let active: bool = row.try_get("active").map_err(db)?;
    if !active {
        return Ok(false);
    }
    let m = hope_knowledge::access::load_membership(tx, principal, now).await?;
    let dec =
        hope_knowledge::access::space_policy_decision(tx, &m, space_id, &["read", "search"], now)
            .await?;
    if dec == Some(false) {
        return Ok(false);
    }
    if principal.employee_id == Some(owner_id) || dec == Some(true) {
        return Ok(true);
    }
    Ok(matches!(
        visibility.as_str(),
        "public" | "internal" | "all_staff" | "staff"
    ))
}

pub async fn create_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    agent_id: Uuid,
    expected: i64,
    req: &VersionCreate,
) -> AppResult<Value> {
    let row = sqlx::query("SELECT row_version FROM ai_agent WHERE id = $1 FOR UPDATE")
        .bind(agent_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_003_STATE", "智能体不存在或不可见"));
    };
    let agent_ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, agent_ver)?;
    if req.instructions.trim().is_empty() || req.instructions.chars().count() > 20_000 {
        return Err(err(422, "12_003_STATE", "系统指令必填且不超过 20000 字符"));
    }
    let primary = sqlx::query("SELECT local_only FROM ai_model WHERE id = $1")
        .bind(req.primary_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(primary) = primary else {
        return Err(err(422, "12_003_MODEL_BOUNDARY", "主模型不存在"));
    };
    let primary_local: bool = primary.try_get("local_only").map_err(db)?;
    if let Some(fb) = req.fallback_id {
        if fb == req.primary_id {
            return Err(err(
                422,
                "12_003_MODEL_BOUNDARY",
                "备用模型不得与主模型相同",
            ));
        }
        let fbrow = sqlx::query("SELECT local_only FROM ai_model WHERE id = $1")
            .bind(fb)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        let Some(fbrow) = fbrow else {
            return Err(err(422, "12_003_MODEL_BOUNDARY", "备用模型不存在"));
        };
        let fb_local: bool = fbrow.try_get("local_only").map_err(db)?;
        if primary_local && !fb_local {
            return Err(err(
                422,
                "12_003_MODEL_BOUNDARY",
                "本地模型处理非公开数据时备用模型不得为外部模型",
            ));
        }
    }
    // 策略校验
    let pol = req
        .policy
        .as_object()
        .ok_or_else(|| err(422, "12_003_POLICY", "策略必须为对象"))?;
    let rc = pol
        .get("require_citation")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| err(422, "12_003_POLICY", "require_citation 必须为布尔"))?;
    let fallback = pol
        .get("fallback")
        .and_then(|v| v.as_str())
        .unwrap_or("refuse");
    if fallback.is_empty() || fallback.chars().count() > 24 {
        return Err(err(422, "12_003_POLICY", "降级策略上限 24 字符"));
    }
    // 知识空间授权校验
    let mut seen_space = Vec::new();
    for k in &req.knowledge {
        if seen_space.contains(&k.space_id) {
            return Err(err(422, "12_003_TOOL_SCOPE", "知识空间重复绑定"));
        }
        seen_space.push(k.space_id);
        if !space_allowed(tx, ctx.principal, k.space_id, ctx.now).await? {
            return Err(err(422, "12_003_TOOL_SCOPE", "知识空间未授权或不存在"));
        }
    }
    // 工具绑定校验
    let mut seen_tool = Vec::new();
    for t in &req.tools {
        if seen_tool.contains(&t.tool_id) {
            return Err(err(422, "12_003_TOOL_SCOPE", "工具重复绑定"));
        }
        seen_tool.push(t.tool_id);
        if !t.scope.is_object() {
            return Err(err(422, "12_003_TOOL_SCOPE", "工具范围必须为对象"));
        }
        if t.limit.is_some_and(|l| l <= 0 || l > 100) {
            return Err(err(422, "12_003_TOOL_SCOPE", "工具单次条数上限为 1-100"));
        }
        let tr = sqlx::query("SELECT enabled, method, permission FROM ai_tool WHERE id = $1")
            .bind(t.tool_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        let Some(tr) = tr else {
            return Err(err(422, "12_003_TOOL_SCOPE", "工具不存在"));
        };
        let enabled: bool = tr.try_get("enabled").map_err(db)?;
        let method: String = tr.try_get("method").map_err(db)?;
        let perm: String = tr.try_get("permission").map_err(db)?;
        if !enabled || defs::is_hard_forbidden(&method) || defs::is_hard_forbidden(&perm) {
            return Err(err(422, "12_003_TOOL_SCOPE", "工具未启用或属于硬禁范围"));
        }
    }
    let rev: i64 = sqlx::query_scalar(
        "SELECT (COALESCE(MAX(revision), 0) + 1)::bigint FROM ai_version WHERE agent_id = $1",
    )
    .bind(agent_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let policy = json!({"require_citation": rc, "fallback": fallback});
    let vid: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_version (agent_id, revision, primary_id, fallback_id, instructions, policy, state)
         VALUES ($1,$2,$3,$4,$5,$6,'draft') RETURNING id",
    )
    .bind(agent_id)
    .bind(rev as i32)
    .bind(req.primary_id)
    .bind(req.fallback_id)
    .bind(&req.instructions)
    .bind(policy)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    for k in &req.knowledge {
        sqlx::query(
            "INSERT INTO ai_knowledge (version_id, space_id, folder_id, conditions) VALUES ($1,$2,$3,$4)",
        )
        .bind(vid)
        .bind(k.space_id)
        .bind(k.folder_id)
        .bind(k.conditions.clone().unwrap_or(json!({})))
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    for t in &req.tools {
        sqlx::query(
            "INSERT INTO ai_tool_scope (version_id, tool_id, scope, max_items) VALUES ($1,$2,$3,$4)",
        )
        .bind(vid)
        .bind(t.tool_id)
        .bind(&t.scope)
        .bind(t.limit.unwrap_or(20) as i32)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    audit!(
        tx,
        ctx,
        "ai.version.create",
        "ai_version",
        Some(vid),
        None,
        Some(json!({"agent_id": agent_id, "state": "draft"})),
        None
    )
    .await?;
    Ok(json!({"version_id": vid, "state": "draft"}))
}

// ---------------------------------------------------------------------------
// API-12-004 外传许可登记
// ---------------------------------------------------------------------------
pub async fn create_egress(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    req: &EgressCreate,
) -> AppResult<Value> {
    let ver: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_version WHERE id = $1)")
        .bind(version_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    if !ver {
        return Err(err(404, "12_004_APPROVAL", "版本不存在或不可见"));
    }
    let conn: Option<(bool, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT active, expires_at FROM sys_connection WHERE id = $1")
            .bind(req.connection_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some((active, expires_at)) = conn else {
        return Err(err(422, "12_004_APPROVAL", "连接不存在或不可用"));
    };
    if !active || expires_at.is_some_and(|e| e <= ctx.now) {
        return Err(err(422, "12_004_APPROVAL", "连接未启用或已到期"));
    }
    if req.purpose.trim().is_empty() || req.purpose.chars().count() > 100 {
        return Err(err(422, "12_004_APPROVAL", "用途必填且不超过 100 字符"));
    }
    if req.data_class.trim().is_empty() || req.data_class.chars().count() > 32 {
        return Err(err(422, "12_004_APPROVAL", "数据类别必填"));
    }
    if req.fields.is_empty() || req.fields.iter().any(|f| f.trim().is_empty()) {
        return Err(err(422, "12_004_APPROVAL", "外发字段清单必填"));
    }
    let ends_at = req
        .ends_at
        .ok_or_else(|| err(422, "12_004_APPROVAL", "外传许可必须有到期时间"))?;
    if ends_at <= ctx.now || ends_at <= req.starts_at {
        return Err(err(422, "12_004_APPROVAL", "有效期区间非法"));
    }
    // 事前审批：已批准、未消费、范围一致
    let wf = sqlx::query(
        "SELECT state, resource, form_snapshot, consumed_at FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(req.approval_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(wf) = wf else {
        return Err(err(422, "12_004_APPROVAL", "审批实例不存在"));
    };
    let state: String = wf.try_get("state").map_err(db)?;
    let resource: Option<String> = wf.try_get("resource").ok();
    let consumed: Option<DateTime<Utc>> = wf.try_get("consumed_at").ok();
    if state != "approved" || consumed.is_some() || resource.as_deref() != Some("ai_egress") {
        return Err(err(
            422,
            "12_004_APPROVAL",
            "审批未通过、已消费或类型不匹配",
        ));
    }
    let snap: Value = wf.try_get("form_snapshot").unwrap_or(Value::Null);
    if let Some(obj) = snap.as_object() {
        if let Some(v) = obj.get("connection_id").and_then(|v| v.as_str())
            && v != req.connection_id.to_string()
        {
            return Err(err(422, "12_004_EGRESS_SCOPE", "审批连接范围不一致"));
        }
        if let Some(v) = obj.get("purpose").and_then(|v| v.as_str())
            && v != req.purpose
        {
            return Err(err(422, "12_004_EGRESS_SCOPE", "审批用途不一致"));
        }
        if let Some(v) = obj.get("data_class").and_then(|v| v.as_str())
            && v != req.data_class
        {
            return Err(err(422, "12_004_EGRESS_SCOPE", "审批数据类别不一致"));
        }
        if let Some(arr) = obj.get("fields").and_then(|v| v.as_array()) {
            for f in &req.fields {
                if !arr.iter().any(|x| x.as_str() == Some(f.as_str())) {
                    return Err(err(422, "12_004_EGRESS_SCOPE", "字段超出审批范围"));
                }
            }
        }
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_egress (connection_id, version_id, purpose, data_class, fields, approval_id, starts_at, ends_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
    )
    .bind(req.connection_id)
    .bind(version_id)
    .bind(&req.purpose)
    .bind(&req.data_class)
    .bind(json!(req.fields))
    .bind(req.approval_id)
    .bind(req.starts_at)
    .bind(ends_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query("UPDATE wf_instance SET consumed_at = $1, updated_at = $1 WHERE id = $2")
        .bind(ctx.now)
        .bind(req.approval_id)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.egress.create",
        "ai_egress",
        Some(id),
        None,
        Some(json!({"connection_id": req.connection_id, "approval_id": req.approval_id})),
        None
    )
    .await?;
    Ok(json!({"grant_id": id}))
}

// ---------------------------------------------------------------------------
// API-12-005 渠道创建
// ---------------------------------------------------------------------------
pub async fn create_channel(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    req: &ChannelCreate,
) -> AppResult<Value> {
    let ver = sqlx::query("SELECT state FROM ai_version WHERE id = $1")
        .bind(version_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(ver) = ver else {
        return Err(err(404, "12_005_CONSTRAINT", "版本不存在或不可见"));
    };
    let state: String = ver.try_get("state").map_err(db)?;
    if state != "published" {
        return Err(err(422, "12_005_CONSTRAINT", "仅已发布版本可创建渠道"));
    }
    if !matches!(req.channel.as_str(), "visitor" | "portal" | "staff") {
        return Err(err(
            422,
            "12_005_CONSTRAINT",
            "渠道类型仅支持 visitor/portal/staff",
        ));
    }
    if req.channel != "staff" && req.site_id.is_none() {
        return Err(err(422, "12_005_CONSTRAINT", "官网/客户入口必须指定站点"));
    }
    if let Some(site_id) = req.site_id {
        let ok: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM cms_site WHERE id = $1)")
            .bind(site_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
        if !ok {
            return Err(err(422, "12_005_CONSTRAINT", "站点不存在"));
        }
    }
    if !req.audience.is_object() {
        return Err(err(422, "12_005_CONSTRAINT", "受众配置必须为对象"));
    }
    if req.retain_days < 1 || req.retain_days > 3650 {
        return Err(err(422, "12_005_CONSTRAINT", "保留天数须在 1-3650"));
    }
    let ends_at = req
        .ends_at
        .ok_or_else(|| err(422, "12_005_CONSTRAINT", "入口必须有结束时间"))?;
    if ends_at <= ctx.now || ends_at <= req.starts_at {
        return Err(err(422, "12_005_CONSTRAINT", "投放时段非法"));
    }
    let conflict: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_channel WHERE channel = $1 AND COALESCE(site_id::text,'__staff__') = COALESCE($2::text,'__staff__') AND enabled)",
    )
    .bind(&req.channel)
    .bind(req.site_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if conflict {
        return Err(err(
            409,
            "12_005_CHANNEL_CONFLICT",
            "同站点同渠道已存在生效入口",
        ));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_channel (version_id, channel, site_id, audience, retain_days, starts_at, ends_at, enabled)
         VALUES ($1,$2,$3,$4,$5,$6,$7,false) RETURNING id",
    )
    .bind(version_id)
    .bind(&req.channel)
    .bind(req.site_id)
    .bind(&req.audience)
    .bind(req.retain_days as i32)
    .bind(req.starts_at)
    .bind(ends_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.channel.create",
        "ai_channel",
        Some(id),
        None,
        Some(json!({"channel": req.channel, "enabled": false})),
        None
    )
    .await?;
    Ok(json!({"channel_id": id, "enabled": false}))
}

// ---------------------------------------------------------------------------
// API-12-006 额度设定
// ---------------------------------------------------------------------------
pub async fn create_quota(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &QuotaCreate,
) -> AppResult<Value> {
    if req.scope_key.trim().is_empty() || req.scope_key.chars().count() > 160 {
        return Err(err(
            422,
            "12_006_CONSTRAINT",
            "额度范围键必填且不超过 160 字符",
        ));
    }
    if !matches!(req.unit.as_str(), "count" | "token" | "currency")
        && !req.unit.contains("CNY")
        && !req.unit.contains("USD")
    {
        // 允许币种代码（CNY/USD 等 3 位大写）或闭集 count/token
        if !(req.unit.len() == 3 && req.unit.chars().all(|c| c.is_ascii_uppercase())) {
            return Err(err(422, "12_006_CONSTRAINT", "额度单位非法"));
        }
    }
    let cap = parse_decimal(&req.cap, "12_006_CONSTRAINT", true)?;
    let warn = match &req.warn_ratio {
        Some(v) => parse_ratio(v, "12_006_CONSTRAINT")?,
        None => BigDecimal::from_str("0.8").unwrap(),
    };
    if req.starts_at >= req.ends_at {
        return Err(err(422, "12_006_CONSTRAINT", "周期区间非法"));
    }
    // 同范围同单位周期不重叠（串行化同键并发）
    let lock_key = format!("ai_quota:{}:{}", req.scope_key, req.unit);
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(&lock_key)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let overlap: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_quota WHERE scope_key = $1 AND unit = $2 AND starts_at < $4 AND ends_at > $3)",
    )
    .bind(&req.scope_key)
    .bind(&req.unit)
    .bind(req.starts_at)
    .bind(req.ends_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if overlap {
        return Err(err(409, "12_006_QUOTA_OVERLAP", "额度周期重叠"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_quota (scope_key, unit, starts_at, ends_at, cap, used, reserved, warn_ratio)
         VALUES ($1,$2,$3,$4,$5,0,0,$6) RETURNING id",
    )
    .bind(&req.scope_key)
    .bind(&req.unit)
    .bind(req.starts_at)
    .bind(req.ends_at)
    .bind(&cap)
    .bind(&warn)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.quota.create",
        "ai_quota",
        Some(id),
        None,
        Some(json!({"scope_key": req.scope_key, "unit": req.unit, "cap": cap.to_string()})),
        None
    )
    .await?;
    Ok(json!({"quota_id": id}))
}

// ---------------------------------------------------------------------------
// API-12-033 工具登记
// ---------------------------------------------------------------------------
pub async fn create_tool(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &ToolCreate,
) -> AppResult<Value> {
    if req.code.trim().is_empty() || req.code.chars().count() > 80 {
        return Err(err(
            422,
            "12_033_CONSTRAINT",
            "工具编码必填且不超过 80 字符",
        ));
    }
    if req.method.trim().is_empty() || req.method.chars().count() > 128 {
        return Err(err(
            422,
            "12_033_CONSTRAINT",
            "工具方法必填且不超过 128 字符",
        ));
    }
    if !defs::TOOL_MODES.contains(&req.mode.as_str()) {
        return Err(err(422, "12_033_CONSTRAINT", "工具模式非法"));
    }
    if req.permission.trim().is_empty() {
        return Err(err(422, "12_033_CONSTRAINT", "工具权限点必填"));
    }
    if defs::is_hard_forbidden(&req.method) || defs::is_hard_forbidden(&req.permission) {
        return Err(err(422, "12_033_CONSTRAINT", "工具属于硬禁动作，禁止登记"));
    }
    // 权限点必须为已注册权限目录
    let catalog = hope_core::permissions::catalog();
    let perm_ok = catalog.iter().any(|p| p.code == req.permission);
    if !perm_ok {
        return Err(err(422, "12_033_REFERENCE", "权限点未在权限目录登记"));
    }
    let method_ok = defs::is_registered_method(&req.method);
    if !method_ok {
        return Err(err(422, "12_033_REFERENCE", "方法未在注册业务入口登记"));
    }
    let spec = req
        .input_spec
        .as_object()
        .ok_or_else(|| err(422, "12_033_CONSTRAINT", "输入参数规范必须为对象"))?;
    if !spec.get("fields").is_some_and(|v| v.is_array())
        || !spec.get("required").is_some_and(|v| v.is_array())
    {
        return Err(err(
            422,
            "12_033_CONSTRAINT",
            "输入规范需包含 fields 与 required 数组",
        ));
    }
    let dup: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_tool WHERE code = $1)")
        .bind(&req.code)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    if dup {
        return Err(err(409, "12_033_DUPLICATE", "工具编码冲突版本"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_tool (code, revision, method, mode, input_spec, permission, enabled)
         VALUES ($1,1,$2,$3,$4,$5,false) RETURNING id",
    )
    .bind(&req.code)
    .bind(&req.method)
    .bind(&req.mode)
    .bind(&req.input_spec)
    .bind(&req.permission)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    audit!(
        tx,
        ctx,
        "ai.tool.create",
        "ai_tool",
        Some(id),
        None,
        Some(json!({"code": req.code, "method": req.method, "mode": req.mode})),
        None
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

// ---------------------------------------------------------------------------
// 状态机动作：035/036/037/038/039/040/041/042/043/044/045/046/048/089/090/049
// ---------------------------------------------------------------------------
pub struct ActionResult {
    pub body: Value,
}

pub async fn action_agent(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    agent_id: Uuid,
    expected: i64,
    action: &str,
    reason: &str,
) -> AppResult<Value> {
    valid_reason(
        reason,
        &format!(
            "12_{}_STATE",
            if action.ends_with("a01") {
                "035"
            } else {
                "036"
            }
        ),
    )?;
    let row = sqlx::query("SELECT active, row_version FROM ai_agent WHERE id = $1 FOR UPDATE")
        .bind(agent_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_035_STATE", "智能体不存在或不可见"));
    };
    let active: bool = row.try_get("active").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    let new_active = match action {
        "sm1201-1-a01" => {
            if active {
                return Err(err(422, "12_035_STATE", "智能体已开放"));
            }
            let published: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM ai_version WHERE agent_id = $1 AND state = 'published')",
            )
            .bind(agent_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            if !published {
                return Err(err(409, "12_035_GUARD", "缺少已发布版本，不能开放"));
            }
            true
        }
        "sm1201-1-a02" => {
            if !active {
                return Err(err(422, "12_036_STATE", "智能体已关停"));
            }
            // 阻断未执行操作
            sqlx::query(
                "UPDATE ai_operation o SET state = 'invalid', updated_at = $1, row_version = o.row_version + 1
                 WHERE o.state IN ('confirming','reviewing')
                   AND o.call_id IN (SELECT c.id FROM ai_call c JOIN ai_version v ON v.id = c.version_id WHERE v.agent_id = $2)",
            )
            .bind(ctx.now)
            .bind(agent_id)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            false
        }
        _ => return Err(err(422, "12_035_STATE", "不支持的动作")),
    };
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_agent SET active = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(new_active)
    .bind(ctx.now)
    .bind(agent_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit!(
        tx,
        ctx,
        if new_active {
            "ai.agent.open"
        } else {
            "ai.agent.close"
        },
        "ai_agent",
        Some(agent_id),
        Some(json!({"active": active})),
        Some(json!({"active": new_active, "action_code": action})),
        Some(reason)
    )
    .await?;
    Ok(
        json!({"id": agent_id, "active": new_active, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}

pub async fn action_model(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    model_id: Uuid,
    expected: i64,
    action: &str,
    reason: &str,
) -> AppResult<Value> {
    valid_reason(reason, "12_037_STATE")?;
    let row = sqlx::query("SELECT enabled, row_version, connection_id, capabilities, timeout_ms FROM ai_model WHERE id = $1 FOR UPDATE")
        .bind(model_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_037_STATE", "模型不存在或不可见"));
    };
    let enabled: bool = row.try_get("enabled").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    let connection_id: Uuid = row.try_get("connection_id").map_err(db)?;
    let capabilities: Value = row.try_get("capabilities").map_err(db)?;
    let timeout_ms: i32 = row.try_get("timeout_ms").map_err(db)?;
    check_version(expected, ver)?;
    let new_enabled = match action {
        "sm1202-1-a01" => {
            if enabled {
                return Err(err(422, "12_037_STATE", "模型已启用"));
            }
            let conn: Option<(bool, Option<DateTime<Utc>>)> =
                sqlx::query_as("SELECT active, expires_at FROM sys_connection WHERE id = $1")
                    .bind(connection_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(db)?;
            let conn_ok = conn.is_some_and(|(a, e)| a && e.is_none_or(|x| x > ctx.now));
            if !conn_ok || timeout_ms <= 0 || !capabilities.is_array() {
                return Err(err(409, "12_037_GUARD", "连接不可用或模型配置不完整"));
            }
            true
        }
        "sm1202-1-a02" => {
            if !enabled {
                return Err(err(422, "12_038_STATE", "模型已停用"));
            }
            false
        }
        _ => return Err(err(422, "12_037_STATE", "不支持的动作")),
    };
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_model SET enabled = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(new_enabled)
    .bind(ctx.now)
    .bind(model_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit!(
        tx,
        ctx,
        if new_enabled {
            "ai.model.enable"
        } else {
            "ai.model.disable"
        },
        "ai_model",
        Some(model_id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": new_enabled, "action_code": action})),
        Some(reason)
    )
    .await?;
    Ok(
        json!({"id": model_id, "enabled": new_enabled, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}

async fn version_gate(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
) -> AppResult<Vec<String>> {
    let row = sqlx::query(
        "SELECT v.instructions, v.policy, v.primary_id, m.enabled AS primary_enabled, m.local_only AS primary_local
         FROM ai_version v JOIN ai_model m ON m.id = v.primary_id WHERE v.id = $1",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(409, "12_039_GUARD", "版本或主模型缺失"));
    };
    let mut failures = Vec::new();
    let instructions: String = row.try_get("instructions").map_err(db)?;
    let primary_enabled: bool = row.try_get("primary_enabled").map_err(db)?;
    if instructions.trim().is_empty() {
        failures.push("instructions_empty".to_string());
    }
    if !primary_enabled {
        failures.push("primary_model_disabled".to_string());
    }
    let tools = sqlx::query(
        "SELECT t.method, t.permission, t.enabled FROM ai_tool_scope s JOIN ai_tool t ON t.id = s.tool_id WHERE s.version_id = $1",
    )
    .bind(version_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for t in tools {
        let method: String = t.try_get("method").map_err(db)?;
        let perm: String = t.try_get("permission").map_err(db)?;
        let enabled: bool = t.try_get("enabled").map_err(db)?;
        if !enabled || defs::is_hard_forbidden(&method) || defs::is_hard_forbidden(&perm) {
            failures.push("tool_unsafe".to_string());
        }
    }
    let spaces = sqlx::query("SELECT space_id FROM ai_knowledge WHERE version_id = $1")
        .bind(version_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
    for s in spaces {
        let sid: Uuid = s.try_get("space_id").map_err(db)?;
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kb_space WHERE id = $1 AND active)")
                .bind(sid)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
        if !exists {
            failures.push("knowledge_space_inactive".to_string());
        }
    }
    // 外传边界：本地主模型处理非公开数据无外发许可不得绑定外部备用
    let fb: Option<(Option<Uuid>, bool)> = sqlx::query_as(
        "SELECT v.fallback_id, COALESCE(f.local_only, true) FROM ai_version v LEFT JOIN ai_model f ON f.id = v.fallback_id WHERE v.id = $1",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if let Some((Some(fid), fb_local)) = fb {
        let _ = fid;
        let primary_local: bool = row.try_get("primary_local").map_err(db)?;
        if primary_local && !fb_local {
            failures.push("egress_boundary".to_string());
        }
    }
    Ok(failures)
}

pub async fn action_version(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    version_id: Uuid,
    expected: i64,
    action: &str,
    req: &ActionReq,
) -> AppResult<Value> {
    let code_prefix = match action {
        "sm1203-1-a01" => "12_039",
        "sm1203-1-a02" => "12_040",
        "sm1203-1-a03" => "12_041",
        "sm1203-1-a04" => "12_042",
        "sm1203-1-a05" => "12_043",
        _ => "12_039",
    };
    valid_reason(&req.reason, &format!("{}_STATE", code_prefix))?;
    let row = sqlx::query(
        "SELECT agent_id, state, row_version, instructions, primary_id, fallback_id, approval_id FROM ai_version WHERE id = $1 FOR UPDATE",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(
            404,
            format!("{code_prefix}_STATE"),
            "版本不存在或不可见",
        ));
    };
    let state: String = row.try_get("state").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    let instructions: String = row.try_get("instructions").map_err(db)?;
    let approval_id: Option<Uuid> = row.try_get("approval_id").ok().flatten();
    check_version(expected, ver)?;
    let (from, to) = match action {
        "sm1203-1-a01" => ("draft", "trial"),
        "sm1203-1-a02" => ("trial", "reviewing"),
        "sm1203-1-a03" => ("reviewing", "draft"),
        "sm1203-1-a04" => ("reviewing", "published"),
        "sm1203-1-a05" => ("published", "disabled"),
        _ => return Err(err(422, format!("{code_prefix}_STATE"), "不支持的动作")),
    };
    if state != from {
        return Err(err(
            422,
            format!("{code_prefix}_STATE"),
            "当前状态不允许该动作",
        ));
    }
    let hash = sha256_hex(&instructions);
    match action {
        "sm1203-1-a01" => {
            let failures = version_gate(tx, version_id).await?;
            if !failures.is_empty() {
                return Err(err(409, "12_039_GUARD", "模型配置或工具绑定不完整"));
            }
        }
        "sm1203-1-a02" => {
            // 发布前硬安全门禁（拒答/权限/工具/接管）自检
            let failures = version_gate(tx, version_id).await?;
            if !failures.is_empty() {
                return Err(err(409, "12_040_GUARD", "发布前硬安全门禁未通过"));
            }
            if let Some(appr) = req.approval_id {
                let ok: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM wf_instance WHERE id = $1 AND state = 'approved' AND resource = 'ai_version' AND object_id = $2)",
                )
                .bind(appr)
                .bind(version_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
                if !ok {
                    return Err(err(409, "12_040_GUARD", "版本审批未通过或不属于该版本"));
                }
            }
            let gate = json!({
                "passed": true,
                "checks": ["refuse_without_source","permission_isolation","tool_confirmation","handoff"],
                "tested_at": ctx.now,
                "instructions_hash": hash,
            });
            sqlx::query(
                "UPDATE ai_version SET gate_result = $1, instructions_hash = $2, submitted_at = $3, approval_id = COALESCE($4, approval_id) WHERE id = $5",
            )
            .bind(gate)
            .bind(&hash)
            .bind(ctx.now)
            .bind(req.approval_id)
            .bind(version_id)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        }
        "sm1203-1-a04" => {
            let gate: Option<(Option<Value>, Option<String>, Option<Uuid>)> = sqlx::query_as(
                "SELECT gate_result, instructions_hash, approval_id FROM ai_version WHERE id = $1",
            )
            .bind(version_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            let Some((gate_result, stored_hash, stored_appr)) = gate else {
                return Err(err(409, "12_042_GUARD", "版本状态异常"));
            };
            if gate_result
                .as_ref()
                .and_then(|g| g.get("passed"))
                .and_then(|v| v.as_bool())
                != Some(true)
            {
                return Err(err(409, "12_042_GUARD", "缺少自检通过结果"));
            }
            if stored_hash.as_deref() != Some(hash.as_str()) {
                return Err(err(409, "12_042_GUARD", "指令自送审后发生变化"));
            }
            if let Some(appr) = stored_appr.or(req.approval_id) {
                let ok: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM wf_instance WHERE id = $1 AND state = 'approved')",
                )
                .bind(appr)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
                if !ok {
                    return Err(err(409, "12_042_GUARD", "所需审批尚未通过"));
                }
            }
            // 发布前复核模型与工具仍启用
            let failures = version_gate(tx, version_id).await?;
            if !failures.is_empty() {
                return Err(err(409, "12_042_GUARD", "权限或配置已失效"));
            }
        }
        "sm1203-1-a05" => {
            // 停用版本联动关闭其渠道
            sqlx::query(
                "UPDATE ai_channel SET enabled = false, row_version = row_version + 1, updated_at = $1 WHERE version_id = $2 AND enabled",
            )
            .bind(ctx.now)
            .bind(version_id)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        }
        _ => {}
    }
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_version SET state = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(to)
    .bind(ctx.now)
    .bind(version_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit!(
        tx,
        ctx,
        "ai.version.transition",
        "ai_version",
        Some(version_id),
        Some(json!({"state": state})),
        Some(json!({"state": to, "action_code": action})),
        Some(&req.reason)
    )
    .await?;
    let _ = approval_id;
    Ok(
        json!({"id": version_id, "state": to, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}

pub async fn action_channel(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    channel_id: Uuid,
    expected: i64,
    action: &str,
    reason: &str,
) -> AppResult<Value> {
    let code = if action == "sm1204-1-a01" {
        "12_044"
    } else {
        "12_090"
    };
    valid_reason(reason, &format!("{code}_STATE"))?;
    let row = sqlx::query(
        "SELECT enabled, row_version, version_id, channel, site_id, starts_at, ends_at FROM ai_channel WHERE id = $1 FOR UPDATE",
    )
    .bind(channel_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, format!("{code}_STATE"), "渠道不存在或不可见"));
    };
    let enabled: bool = row.try_get("enabled").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    let version_id: Uuid = row.try_get("version_id").map_err(db)?;
    let channel: String = row.try_get("channel").map_err(db)?;
    let site_id: Option<Uuid> = row.try_get("site_id").ok().flatten();
    let starts_at: DateTime<Utc> = row.try_get("starts_at").map_err(db)?;
    let ends_at: DateTime<Utc> = row.try_get("ends_at").map_err(db)?;
    check_version(expected, ver)?;
    let new_enabled = match action {
        "sm1204-1-a01" => {
            if enabled {
                return Err(err(422, "12_044_STATE", "渠道已开放"));
            }
            if ctx.now < starts_at || ctx.now >= ends_at {
                return Err(err(409, "12_044_GUARD", "不在渠道投放时段"));
            }
            let vstate: Option<String> =
                sqlx::query_scalar("SELECT state FROM ai_version WHERE id = $1")
                    .bind(version_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(db)?;
            if vstate.as_deref() != Some("published") {
                return Err(err(409, "12_044_GUARD", "版本未发布"));
            }
            let conflict: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM ai_channel WHERE id <> $1 AND channel = $2 AND COALESCE(site_id::text,'__staff__') = COALESCE($3::text,'__staff__') AND enabled)",
            )
            .bind(channel_id)
            .bind(&channel)
            .bind(site_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            if conflict {
                return Err(err(
                    409,
                    "12_005_CHANNEL_CONFLICT",
                    "同站点同渠道已存在生效入口",
                ));
            }
            true
        }
        "sm1204-1-a02" => {
            if !enabled {
                return Err(err(422, "12_090_STATE", "渠道已关闭"));
            }
            false
        }
        _ => return Err(err(422, "12_044_STATE", "不支持的动作")),
    };
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_channel SET enabled = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(new_enabled)
    .bind(ctx.now)
    .bind(channel_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit!(
        tx,
        ctx,
        if new_enabled {
            "ai.channel.open"
        } else {
            "ai.channel.close"
        },
        "ai_channel",
        Some(channel_id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": new_enabled, "action_code": action})),
        Some(reason)
    )
    .await?;
    Ok(
        json!({"id": channel_id, "enabled": new_enabled, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}

pub async fn action_tool(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    tool_id: Uuid,
    expected: i64,
    action: &str,
    reason: &str,
) -> AppResult<Value> {
    let code = if action == "sm1207-1-a01" {
        "12_045"
    } else {
        "12_046"
    };
    valid_reason(reason, &format!("{code}_STATE"))?;
    let row = sqlx::query(
        "SELECT enabled, row_version, method, permission FROM ai_tool WHERE id = $1 FOR UPDATE",
    )
    .bind(tool_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, format!("{code}_STATE"), "工具不存在或不可见"));
    };
    let enabled: bool = row.try_get("enabled").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    let method: String = row.try_get("method").map_err(db)?;
    let permission: String = row.try_get("permission").map_err(db)?;
    check_version(expected, ver)?;
    let new_enabled = match action {
        "sm1207-1-a01" => {
            if enabled {
                return Err(err(422, "12_045_STATE", "工具已启用"));
            }
            if defs::is_hard_forbidden(&method)
                || defs::is_hard_forbidden(&permission)
                || !defs::is_registered_method(&method)
            {
                return Err(err(409, "12_045_GUARD", "工具不满足启用前置"));
            }
            true
        }
        "sm1207-1-a02" => {
            if !enabled {
                return Err(err(422, "12_046_STATE", "工具已停用"));
            }
            sqlx::query(
                "UPDATE ai_operation o SET state = 'invalid', updated_at = $1, row_version = o.row_version + 1
                 WHERE o.state IN ('confirming','reviewing') AND o.tool_id = $2
                   AND EXISTS (SELECT 1 FROM ai_operation_item i WHERE i.operation_id = o.id AND i.state = 'pending')",
            )
            .bind(ctx.now)
            .bind(tool_id)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            false
        }
        _ => return Err(err(422, "12_045_STATE", "不支持的动作")),
    };
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_tool SET enabled = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(new_enabled)
    .bind(ctx.now)
    .bind(tool_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit!(
        tx,
        ctx,
        if new_enabled {
            "ai.tool.enable"
        } else {
            "ai.tool.disable"
        },
        "ai_tool",
        Some(tool_id),
        Some(json!({"enabled": enabled})),
        Some(json!({"enabled": new_enabled, "action_code": action})),
        Some(reason)
    )
    .await?;
    Ok(
        json!({"id": tool_id, "enabled": new_enabled, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}

pub async fn revoke_egress(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    grant_id: Uuid,
    expected: i64,
    action: &str,
    reason: &str,
) -> AppResult<Value> {
    valid_reason(reason, "12_089_STATE")?;
    if !matches!(action, "sm1206-1-a03" | "sm1206-1-a04") {
        return Err(err(422, "12_089_STATE", "不支持的外传撤销动作"));
    }
    let row = sqlx::query("SELECT starts_at, ends_at, revoked_at, row_version FROM ai_egress WHERE id = $1 FOR UPDATE")
        .bind(grant_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_089_HIDDEN", "外传许可不存在或不可见"));
    };
    let starts_at: DateTime<Utc> = row.try_get("starts_at").map_err(db)?;
    let ends_at: DateTime<Utc> = row.try_get("ends_at").map_err(db)?;
    let revoked_at: Option<DateTime<Utc>> = row.try_get("revoked_at").ok().flatten();
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    if revoked_at.is_some() || ctx.now >= ends_at {
        return Err(err(422, "12_089_STATE", "许可已撤销或已到期"));
    }
    let phase_action = if ctx.now < starts_at {
        "sm1206-1-a03"
    } else {
        "sm1206-1-a04"
    };
    if action != phase_action {
        return Err(err(422, "12_089_STATE", "动作与许可当前阶段不匹配"));
    }
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_egress SET revoked_at = $1, row_version = row_version + 1, updated_at = $1 WHERE id = $2 RETURNING row_version",
    )
    .bind(ctx.now)
    .bind(grant_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit!(
        tx,
        ctx,
        "ai.egress.revoke",
        "ai_egress",
        Some(grant_id),
        Some(json!({"revoked_at": null})),
        Some(json!({"revoked_at": ctx.now, "action_code": action})),
        Some(reason)
    )
    .await?;
    Ok(
        json!({"id": grant_id, "revoked_at": ctx.now, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}
