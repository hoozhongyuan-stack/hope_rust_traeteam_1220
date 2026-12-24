use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult, Principal, find_transition, format_beijing};
use hope_db::audit::{self, AuditEvent};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::models::{
    CalendarException, CompanyProfile, CreateCalendar, CreateDictItem, CreateEntity,
    SettingPreview, Shift, UpdateDictItem,
};
use crate::state::{SM1501_1, SM1505_1, SM1510_1};

/// 预览凭据有效期（分钟）：绑定操作者，超时失效（API-15-004 15_004_PREVIEW）。
pub const PREVIEW_TTL_MINUTES: i64 = 30;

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
}

fn require_len(field: &str, value: &str, min: usize, max: usize) -> AppResult<()> {
    let len = value.trim().chars().count();
    if len < min || len > max {
        return Err(ApiError::invalid_field(
            field,
            format!("长度需在 {min}..={max} 字符之间"),
        ));
    }
    Ok(())
}

fn check_if_match(header: Option<&str>, current: i64) -> AppResult<()> {
    let Some(raw) = header else {
        return Err(ApiError::version_required());
    };
    let parsed: i64 = raw
        .trim()
        .trim_matches('"')
        .parse()
        .map_err(|_| ApiError::invalid_field("If-Match", "版本格式非法"))?;
    if parsed != current {
        return Err(ApiError::stale_version());
    }
    Ok(())
}

async fn write_audit(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    action: &str,
    object_type: &str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
) -> AppResult<Uuid> {
    let event = AuditEvent::allow(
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
    .with_scope(ctx.site_id, ctx.entity_id, ctx.customer_id);
    audit::write_tx(tx, &event)
        .await
        .map_err(ApiError::internal)
}

// ---------------------------------------------------------------------------
// 签约主体
// ---------------------------------------------------------------------------

pub async fn create_entity(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateEntity,
) -> AppResult<Uuid> {
    require_len("code", &input.code, 1, 40)?;
    require_len("name", &input.name, 1, 180)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_entity WHERE code = $1)")
            .bind(input.code.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("15_001_ENTITY_CODE", "主体编号冲突"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_entity (code, name, legal_no, billing, active, disabled_at, created_at, updated_at)
        VALUES ($1, $2, $3, '{}'::jsonb, false, $4, $4, $4)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(input.name.trim())
    .bind(&input.legal_no)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_entity(id);
    write_audit(
        tx,
        &scoped,
        "sys_entity.create",
        "sys_entity",
        Some(id),
        None,
        Some(json!({"code": input.code.trim(), "name": input.name.trim(), "active": false})),
    )
    .await?;
    Ok(id)
}

pub async fn transition_entity(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<(Uuid, bool, i64, String, Uuid)> {
    require_len("reason", reason, 1, 500)?;
    let row = sqlx::query_as::<_, (bool, i64)>(
        "SELECT active, row_version FROM sys_entity WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(if_match, row.1)?;
    let current = if row.0 { "true" } else { "false" };
    let transition = find_transition(&SM1501_1, current, action_code)
        .ok_or_else(|| ApiError::state_conflict("15_042_STATE", "当前状态无适用状态转换"))?;
    if transition.to == "false" {
        let is_default: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM sys_profile WHERE default_entity_id = $1)",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if is_default {
            return Err(ApiError::guard("15_042_GUARD", "默认签约主体不可停用"));
        }
        let active_depts: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM org_dept WHERE entity_id = $1 AND state = 'active'",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if active_depts > 0 {
            return Err(ApiError::guard(
                "15_042_GUARD",
                "主体下仍有启用部门，需先交接",
            ));
        }
        let other_active: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM sys_entity WHERE active = true AND id <> $1")
                .bind(id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if other_active == 0 {
            return Err(ApiError::guard("15_042_GUARD", "至少保留一个启用主体"));
        }
    }
    let new_active = transition.to == "true";
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE sys_entity SET active = $2, disabled_at = CASE WHEN $2 THEN NULL ELSE $3 END, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(new_active)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let scoped = ctx.scoped_entity(id);
    let history_id = write_audit(
        tx,
        &scoped,
        "sys_entity.transition",
        "sys_entity",
        Some(id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "action_code": transition.code, "reason": reason})),
    )
    .await?;
    Ok((
        id,
        new_active,
        new_version,
        transition.code.to_string(),
        history_id,
    ))
}

// ---------------------------------------------------------------------------
// 参数登记与类型校验（API-15-003 409 15_003_PARAM）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    NodeDays,
    RemindRatio,
    EscalateHours,
    BankAccountRef,
    LoginMethods,
    MfaRequired,
    ExportScope,
    RestoreSourceRef,
}

#[derive(Debug, Clone, Copy)]
pub struct ParamDef {
    pub key: &'static str,
    pub kind: ParamKind,
    pub sensitive: bool,
    pub approval_required: bool,
}

const PARAMS: &[ParamDef] = &[
    ParamDef {
        key: "approval.node_days",
        kind: ParamKind::NodeDays,
        sensitive: false,
        approval_required: false,
    },
    ParamDef {
        key: "approval.remind_ratio",
        kind: ParamKind::RemindRatio,
        sensitive: false,
        approval_required: false,
    },
    ParamDef {
        key: "approval.escalate_hours",
        kind: ParamKind::EscalateHours,
        sensitive: false,
        approval_required: false,
    },
    ParamDef {
        key: "finance.bank_account",
        kind: ParamKind::BankAccountRef,
        sensitive: true,
        approval_required: true,
    },
    ParamDef {
        key: "security.login_methods",
        kind: ParamKind::LoginMethods,
        sensitive: false,
        approval_required: true,
    },
    ParamDef {
        key: "security.mfa_required",
        kind: ParamKind::MfaRequired,
        sensitive: false,
        approval_required: true,
    },
    ParamDef {
        key: "data.export_scope",
        kind: ParamKind::ExportScope,
        sensitive: false,
        approval_required: true,
    },
    ParamDef {
        key: "restore.source",
        kind: ParamKind::RestoreSourceRef,
        sensitive: true,
        approval_required: true,
    },
];

pub fn param_def(param_key: &str) -> Option<&'static ParamDef> {
    PARAMS.iter().find(|p| p.key == param_key)
}

fn decimal_ratio_ok(raw: &str) -> bool {
    let raw = raw.trim();
    let (whole, frac) = match raw.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (raw, None),
    };
    if whole.is_empty() || !whole.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if let Some(f) = frac
        && (f.is_empty() || !f.chars().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    let whole_val: u32 = whole.parse().unwrap_or(999);
    whole_val <= 1 && !(whole_val == 1 && frac.is_some_and(|f| f.chars().any(|c| c != '0')))
}

fn validate_param_value(def: &ParamDef, value: &Value) -> AppResult<()> {
    let Some(map) = value.as_object() else {
        return Err(ApiError::invalid_field("value", "value 必须为对象"));
    };
    let only_key = |expected: &str| -> AppResult<&Value> {
        if map.len() != 1 || !map.contains_key(expected) {
            return Err(ApiError::invalid_field(
                "value",
                format!("仅允许配置键 {expected}"),
            ));
        }
        Ok(&map[expected])
    };
    match def.kind {
        ParamKind::NodeDays => {
            let v = only_key("days")?;
            let n = v
                .as_i64()
                .ok_or_else(|| ApiError::invalid_field("value.days", "必须为整数"))?;
            if !(1..=30).contains(&n) {
                return Err(ApiError::invalid_field("value.days", "需在 1..=30"));
            }
        }
        ParamKind::EscalateHours => {
            let v = only_key("hours")?;
            let n = v
                .as_i64()
                .ok_or_else(|| ApiError::invalid_field("value.hours", "必须为整数"))?;
            if !(1..=168).contains(&n) {
                return Err(ApiError::invalid_field("value.hours", "需在 1..=168"));
            }
        }
        ParamKind::RemindRatio => {
            let v = only_key("ratio")?;
            let s = v
                .as_str()
                .ok_or_else(|| ApiError::invalid_field("value.ratio", "必须为十进制字符串"))?;
            if !decimal_ratio_ok(s) {
                return Err(ApiError::invalid_field(
                    "value.ratio",
                    "需在 0..=1 的十进制",
                ));
            }
        }
        ParamKind::BankAccountRef | ParamKind::RestoreSourceRef => {
            let v = only_key("credential_ref")?;
            let s = v.as_str().ok_or_else(|| {
                ApiError::invalid_field("value.credential_ref", "敏感值仅允许凭据引用")
            })?;
            if s.trim().is_empty() || s.chars().count() > 200 {
                return Err(ApiError::invalid_field(
                    "value.credential_ref",
                    "凭据引用必填且不超过 200 字符",
                ));
            }
        }
        ParamKind::LoginMethods => {
            let v = only_key("methods")?;
            let arr = v
                .as_array()
                .ok_or_else(|| ApiError::invalid_field("value.methods", "必须为数组"))?;
            if arr.is_empty() {
                return Err(ApiError::invalid_field("value.methods", "至少一种登录方式"));
            }
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| ApiError::invalid_field("value.methods", "元素必须为字符串"))?;
                if !matches!(s, "password" | "mfa" | "sso" | "oidc") {
                    return Err(ApiError::invalid_field("value.methods", "未知登录方式"));
                }
            }
        }
        ParamKind::MfaRequired => {
            let v = only_key("enabled")?;
            if !v.is_boolean() {
                return Err(ApiError::invalid_field("value.enabled", "必须为布尔"));
            }
        }
        ParamKind::ExportScope => {
            let v = only_key("scope")?;
            let s = v
                .as_str()
                .ok_or_else(|| ApiError::invalid_field("value.scope", "必须为字符串"))?;
            if !matches!(s, "self" | "dept" | "all") {
                return Err(ApiError::invalid_field(
                    "value.scope",
                    "仅允许 self/dept/all",
                ));
            }
        }
    }
    Ok(())
}

fn redact_param_value(def: &ParamDef, value: &Value) -> Value {
    if def.sensitive {
        json!({"credential_ref": "[REDACTED]"})
    } else {
        value.clone()
    }
}

async fn infer_scope_type(
    tx: &mut Transaction<'_, Postgres>,
    scope_key: &str,
) -> AppResult<String> {
    if scope_key == "instance" || scope_key == "global" {
        return Ok("instance".to_string());
    }
    if let Ok(uuid) = Uuid::parse_str(scope_key) {
        if sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM cms_site WHERE id = $1)")
            .bind(uuid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        {
            return Ok("site".to_string());
        }
        if sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM sys_entity WHERE id = $1)")
            .bind(uuid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        {
            return Ok("entity".to_string());
        }
        if sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM org_dept WHERE id = $1)")
            .bind(uuid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        {
            return Ok("dept".to_string());
        }
    }
    Ok("object".to_string())
}

fn approval_error(code: &str, message: &str) -> ApiError {
    if code == "15_004_APPROVAL" {
        ApiError::guard(code, message)
    } else {
        ApiError::state_conflict(code, message)
    }
}

/// 参数版本审批目标范围：按参数作用域（站点/主体/部门）构造，供复核人范围校验（B1-R12）。
async fn setting_approval_target(
    tx: &mut Transaction<'_, Postgres>,
    setting_id: Uuid,
) -> AppResult<hope_core::TargetObject> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT scope_type, scope_key FROM sys_setting WHERE id = $1")
            .bind(setting_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let mut target = hope_core::TargetObject {
        resource: "sys_setting",
        id: setting_id,
        ..Default::default()
    };
    if let Some((scope_type, scope_key)) = row {
        match scope_type.as_str() {
            "site" => target.site_id = scope_key.parse().ok(),
            "entity" => target.entity_id = scope_key.parse().ok(),
            "dept" => {
                if let Ok(dept) = scope_key.parse::<Uuid>() {
                    let dt = hope_iam::dept_target(tx, dept).await?;
                    target.dept_id = dt.dept_id;
                    target.dept_ancestors = dt.dept_ancestors;
                    target.entity_id = dt.entity_id;
                }
            }
            _ => {}
        }
    }
    Ok(target)
}

/// 校验并一次性消费复核审批单（与 iam 同口径，B1-R03）：
/// 真实存在、已通过、类型/目标对象/动作/送审原版本一致、提交人本人、复核人非提交人且有权；
/// 消费标记与业务变更同事务提交，重复使用与跨对象复用一律拒绝。
#[allow(clippy::too_many_arguments)]
async fn validate_setting_approval(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    approval_id: Option<Uuid>,
    object_id: Uuid,
    action: &str,
    source_version: i64,
    invalid_code: &str,
) -> AppResult<Uuid> {
    let Some(approval_id) = approval_id else {
        return Err(approval_error(invalid_code, "缺少复核审批单"));
    };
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
        ),
    >(
        "SELECT resource, object_id, action, source_version, state, applicant_id, decided_by, consumed_at FROM wf_instance WHERE id = $1 FOR UPDATE",
    )
    .bind(approval_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| approval_error(invalid_code, "复核审批单不存在"))?;
    let (
        res,
        target_object,
        target_action,
        target_version,
        state,
        applicant,
        decided_by,
        consumed_at,
    ) = row;
    if res != "sys_setting" || state != "approved" {
        return Err(approval_error(invalid_code, "复核审批单未通过或类型不符"));
    }
    if target_object != object_id || target_action != action {
        return Err(approval_error(invalid_code, "审批单与目标对象或动作不符"));
    }
    if target_version != source_version {
        return Err(approval_error(
            invalid_code,
            "审批期间原单已变更，需重新送审",
        ));
    }
    if consumed_at.is_some() {
        return Err(approval_error(invalid_code, "审批单已使用，不可重复使用"));
    }
    if applicant != ctx.principal.account_id {
        return Err(approval_error(invalid_code, "审批单提交人与当前操作人不符"));
    }
    let Some(decided_by) = decided_by else {
        return Err(approval_error(invalid_code, "复核审批单缺少复核人"));
    };
    if decided_by == applicant || decided_by == ctx.principal.account_id {
        return Err(approval_error(invalid_code, "复核人不得为提交人"));
    }
    // B1-R12：复核人须为在职员工、绑定/任职有效，且有效规则范围覆盖参数作用域目标
    let target = setting_approval_target(tx, object_id).await?;
    if !hope_iam::reviewer_can_review(tx, decided_by, "sys_setting", &target, ctx.now).await? {
        return Err(approval_error(invalid_code, "复核人无权复核该事项"));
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
        return Err(approval_error(invalid_code, "审批单已使用，不可重复使用"));
    }
    Ok(approval_id)
}

async fn validate_evidence(
    tx: &mut Transaction<'_, Postgres>,
    ids: Option<&[Uuid]>,
    invalid_code: &str,
    owner_id: Uuid,
) -> AppResult<()> {
    if let Some(ids) = ids {
        for id in ids {
            // 凭据须为本人名下且已就绪的文件（B1-R10）。
            let ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM sys_file WHERE id = $1 AND status = 'ready' AND owner_id = $2)",
            )
            .bind(id)
            .bind(owner_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::state_conflict(invalid_code, "凭据或复核无效"));
            }
        }
    }
    Ok(())
}

pub async fn preview_setting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &SettingPreview,
) -> AppResult<Value> {
    require_len("param_key", &input.param_key, 1, 96)?;
    require_len("scope_key", &input.scope_key, 1, 80)?;
    let Some(def) = param_def(input.param_key.trim()) else {
        return Err(ApiError::conflict("15_003_PARAM", "未登记参数"));
    };
    validate_param_value(def, &input.value)?;
    if input.starts_at < ctx.now {
        return Err(ApiError::invalid_field(
            "starts_at",
            "预定开始不得早于当前时间",
        ));
    }
    let scope_type = infer_scope_type(tx, input.scope_key.trim()).await?;
    // 同键同范围预览串行化，避免并发 MAX(revision)+1 撞唯一约束（B1-R10）。
    let lock_key = format!(
        "sys_setting:{}:{}:{}",
        input.param_key.trim(),
        scope_type,
        input.scope_key.trim()
    );
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&lock_key)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let revision: i32 = sqlx::query_scalar(
        r#"
        SELECT COALESCE(MAX(revision), 0) + 1 FROM sys_setting
        WHERE param_key = $1 AND scope_type = $2 AND scope_key = $3
        "#,
    )
    .bind(input.param_key.trim())
    .bind(&scope_type)
    .bind(input.scope_key.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let current: Option<(Uuid, Value)> = sqlx::query_as(
        r#"
        SELECT id, value_spec FROM sys_setting
        WHERE param_key = $1 AND scope_type = $2 AND scope_key = $3 AND state = 'active'
        LIMIT 1
        "#,
    )
    .bind(input.param_key.trim())
    .bind(&scope_type)
    .bind(input.scope_key.trim())
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_setting
            (param_key, scope_type, scope_key, revision, value_spec, starts_at, operator_id, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'draft', $8, $8)
        RETURNING id
        "#,
    )
    .bind(input.param_key.trim())
    .bind(&scope_type)
    .bind(input.scope_key.trim())
    .bind(revision)
    .bind(&input.value)
    .bind(input.starts_at)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut impact_ids = Vec::new();
    if let Ok(scope_uuid) = Uuid::parse_str(input.scope_key.trim()) {
        impact_ids.push(scope_uuid);
    }
    if let Some((active_id, _)) = &current {
        impact_ids.push(*active_id);
    }
    let mut scoped = ctx.clone();
    match scope_type.as_str() {
        "site" => scoped.site_id = Uuid::parse_str(input.scope_key.trim()).ok(),
        "entity" => scoped.entity_id = Uuid::parse_str(input.scope_key.trim()).ok(),
        _ => {}
    }
    let redacted_after = redact_param_value(def, &input.value);
    let redacted_before = current.as_ref().map(|(_, v)| redact_param_value(def, v));
    write_audit(
        tx,
        &scoped,
        "sys_setting.preview",
        "sys_setting",
        Some(id),
        redacted_before.as_ref().map(|v| json!({"value": v})),
        Some(json!({
            "param_key": input.param_key.trim(),
            "scope_type": scope_type,
            "scope_key": input.scope_key.trim(),
            "revision": revision,
            "value": redacted_after,
            "state": "draft",
            "sensitive": def.sensitive
        })),
    )
    .await?;
    Ok(json!({
        "preview_id": id,
        "revision": revision,
        "scope_type": scope_type,
        "impact_ids": impact_ids,
        "approval_required": def.approval_required,
        "before": redacted_before,
        "after": redacted_after,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitMode {
    /// API-15-004 提交配置版本
    Direct,
    /// API-15-046 参数版本·提交（状态机动作）
    Action,
}

#[allow(clippy::too_many_arguments)]
pub async fn submit_setting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    mode: SubmitMode,
    preview_id: Uuid,
    if_match: Option<&str>,
    reason: &str,
    evidence_ids: Option<&[Uuid]>,
    approval_id: Option<Uuid>,
) -> AppResult<Value> {
    let (state_code, guard_code, evidence_code) = match mode {
        SubmitMode::Direct => ("15_004_PREVIEW", "15_004_APPROVAL", "15_004_PREVIEW"),
        SubmitMode::Action => ("15_046_STATE", "15_046_GUARD", "15_046_EVIDENCE"),
    };
    let row = sqlx::query_as::<_, (String, i32, String, i64, Option<Uuid>, DateTime<Utc>, DateTime<Utc>, Option<DateTime<Utc>>)>(
        "SELECT state, revision, param_key, row_version, operator_id, created_at, starts_at, ends_at FROM sys_setting WHERE id = $1 FOR UPDATE",
    )
    .bind(preview_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if row.0 != "draft" {
        return Err(ApiError::state_conflict(
            state_code,
            "当前状态无适用状态转换",
        ));
    }
    let transition = find_transition(&SM1505_1, &row.0, "SM1505-1-A01")
        .ok_or_else(|| ApiError::state_conflict(state_code, "当前状态无适用状态转换"))?;
    if mode == SubmitMode::Action {
        check_if_match(if_match, row.3)?;
        require_len("reason", reason, 1, 500)?;
    }
    // 预览凭据绑定操作者与有效期
    if row.4 != Some(ctx.principal.account_id)
        || row.5 + Duration::minutes(PREVIEW_TTL_MINUTES) <= ctx.now
    {
        return Err(ApiError::state_conflict("15_004_PREVIEW", "预览失效"));
    }
    let Some(def) = param_def(&row.2) else {
        return Err(ApiError::conflict("15_003_PARAM", "未登记参数"));
    };
    // 同键同范围生效区间不重叠（仅 scheduled/active 参与）；
    // 对无结束时间的当前生效版本，允许以更晚开始的新版本在其后切换（SM1505-1-A03 结束旧版并切换）。
    let overlap: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM sys_setting s2
            WHERE s2.param_key = (SELECT param_key FROM sys_setting WHERE id = $1)
              AND s2.scope_type = (SELECT scope_type FROM sys_setting WHERE id = $1)
              AND s2.scope_key = (SELECT scope_key FROM sys_setting WHERE id = $1)
              AND s2.id <> $1
              AND s2.state IN ('scheduled', 'active')
              AND (
                (s2.ends_at IS NULL AND $2 <= s2.starts_at)
                OR (s2.ends_at IS NOT NULL
                    AND s2.starts_at < COALESCE($3::timestamptz, 'infinity'::timestamptz)
                    AND s2.ends_at > $2)
              )
        )
        "#,
    )
    .bind(preview_id)
    .bind(row.6)
    .bind(row.7)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if overlap {
        return Err(ApiError::guard(guard_code, "同键同范围生效区间重叠"));
    }
    if mode == SubmitMode::Action {
        validate_evidence(tx, evidence_ids, evidence_code, ctx.principal.account_id).await?;
    }
    let mut final_approval = approval_id;
    if def.approval_required {
        let invalid = match mode {
            SubmitMode::Direct => "15_004_APPROVAL",
            SubmitMode::Action => "15_046_EVIDENCE",
        };
        final_approval = Some(
            validate_setting_approval(
                tx,
                ctx,
                approval_id,
                preview_id,
                "sys_setting.submit",
                row.3,
                invalid,
            )
            .await?,
        );
    } else if let Some(aid) = approval_id {
        validate_setting_approval(
            tx,
            ctx,
            Some(aid),
            preview_id,
            "sys_setting.submit",
            row.3,
            "15_046_EVIDENCE",
        )
        .await?;
    }
    let new_version = row.3 + 1;
    sqlx::query(
        "UPDATE sys_setting SET state = $2, approval_id = COALESCE($3, approval_id), updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(preview_id)
    .bind(transition.to)
    .bind(final_approval)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "sys_setting.submit",
        "sys_setting",
        Some(preview_id),
        Some(json!({"state": row.0, "approval_id": null})),
        Some(json!({
            "state": transition.to,
            "action_code": transition.code,
            "approval_id": final_approval,
            "evidence_ids": evidence_ids,
            "reason": reason,
            "revision": row.1
        })),
    )
    .await?;
    Ok(json!({
        "id": preview_id,
        "revision": row.1,
        "state": transition.to,
        "row_version": new_version,
        "action_code": transition.code,
        "history_id": history_id
    }))
}

#[allow(clippy::too_many_arguments)]
pub async fn cancel_setting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    reason: &str,
    evidence_ids: Option<&[Uuid]>,
    approval_id: Option<Uuid>,
) -> AppResult<Value> {
    require_len("reason", reason, 1, 500)?;
    let row = sqlx::query_as::<_, (String, i64, String, Option<Uuid>)>(
        "SELECT state, row_version, param_key, approval_id FROM sys_setting WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(if_match, row.1)?;
    let transition = find_transition(&SM1505_1, &row.0, "SM1505-1-A02")
        .ok_or_else(|| ApiError::state_conflict("15_047_STATE", "当前状态无适用状态转换"))?;
    validate_evidence(
        tx,
        evidence_ids,
        "15_047_EVIDENCE",
        ctx.principal.account_id,
    )
    .await?;
    if let Some(def) = param_def(&row.2)
        && def.approval_required
    {
        if let Some(aid) = approval_id {
            validate_setting_approval(
                tx,
                ctx,
                Some(aid),
                id,
                "sys_setting.cancel",
                row.1,
                "15_047_EVIDENCE",
            )
            .await?;
        } else if row.3.is_none() {
            return Err(ApiError::state_conflict(
                "15_047_EVIDENCE",
                "缺少复核审批单",
            ));
        }
    } else if let Some(aid) = approval_id {
        validate_setting_approval(
            tx,
            ctx,
            Some(aid),
            id,
            "sys_setting.cancel",
            row.1,
            "15_047_EVIDENCE",
        )
        .await?;
    }
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE sys_setting SET state = $2, cancelled_at = $3, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(transition.to)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "sys_setting.cancel",
        "sys_setting",
        Some(id),
        Some(json!({"state": row.0})),
        Some(json!({
            "state": transition.to,
            "action_code": transition.code,
            "reason": reason,
            "evidence_ids": evidence_ids,
            "approval_id": approval_id
        })),
    )
    .await?;
    Ok(json!({
        "id": id,
        "state": transition.to,
        "row_version": new_version,
        "action_code": transition.code,
        "history_id": history_id
    }))
}

// ---------------------------------------------------------------------------
// 字典
// ---------------------------------------------------------------------------

pub async fn create_dict_item(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateDictItem,
) -> AppResult<(Uuid, i64)> {
    require_len("group_code", &input.group_code, 1, 48)?;
    require_len("code", &input.code, 1, 64)?;
    require_len("label", &input.label, 1, 120)?;
    if let Some(parent_id) = input.parent_id {
        let ok: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_dict_item WHERE id = $1)")
                .bind(parent_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field("parent_id", "上级字典项不存在"));
        }
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sys_dict_item WHERE group_code = $1 AND code = $2)",
    )
    .bind(input.group_code.trim())
    .bind(input.code.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("15_034_DICT_CODE", "同组字典编码冲突"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_dict_item (group_code, code, label, parent_id, sort, active, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, true, $6, $6)
        RETURNING id
        "#,
    )
    .bind(input.group_code.trim())
    .bind(input.code.trim())
    .bind(input.label.trim())
    .bind(input.parent_id)
    .bind(input.sort.unwrap_or(0))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "sys_dict_item.create",
        "sys_dict_item",
        Some(id),
        None,
        Some(json!({
            "group_code": input.group_code.trim(),
            "code": input.code.trim(),
            "label": input.label.trim(),
            "sort": input.sort.unwrap_or(0),
            "active": true
        })),
    )
    .await?;
    Ok((id, 1))
}

pub async fn update_dict_item(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdateDictItem,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (String, i32, i64)>(
        "SELECT label, sort, row_version FROM sys_dict_item WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(if_match, row.2)?;
    let new_label = match &input.label {
        Some(label) => {
            require_len("label", label, 1, 120)?;
            label.trim().to_string()
        }
        None => row.0.clone(),
    };
    let new_sort = input.sort.unwrap_or(row.1);
    let new_version = row.2 + 1;
    sqlx::query(
        "UPDATE sys_dict_item SET label = $2, sort = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(&new_label)
    .bind(new_sort)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "sys_dict_item.update",
        "sys_dict_item",
        Some(id),
        Some(json!({"label": row.0, "sort": row.1})),
        Some(json!({"label": new_label, "sort": new_sort})),
    )
    .await?;
    Ok((id, new_version))
}

pub async fn transition_dict_item(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<(Uuid, bool, i64, String, Uuid)> {
    require_len("reason", reason, 1, 500)?;
    let row = sqlx::query_as::<_, (bool, i64)>(
        "SELECT active, row_version FROM sys_dict_item WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(if_match, row.1)?;
    let current = if row.0 { "true" } else { "false" };
    let transition = find_transition(&SM1510_1, current, action_code)
        .ok_or_else(|| ApiError::state_conflict("15_050_STATE", "当前状态无适用状态转换"))?;
    let new_active = transition.to == "true";
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE sys_dict_item SET active = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(new_active)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "sys_dict_item.transition",
        "sys_dict_item",
        Some(id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "action_code": transition.code, "reason": reason})),
    )
    .await?;
    Ok((
        id,
        new_active,
        new_version,
        transition.code.to_string(),
        history_id,
    ))
}

// ---------------------------------------------------------------------------
// 工作日历
// ---------------------------------------------------------------------------

pub fn valid_timezone(tz: &str) -> bool {
    matches!(
        tz.trim(),
        "UTC"
            | "Asia/Shanghai"
            | "Asia/Hong_Kong"
            | "Asia/Tokyo"
            | "Asia/Singapore"
            | "Asia/Seoul"
            | "Europe/London"
            | "Europe/Paris"
            | "America/New_York"
            | "America/Los_Angeles"
    )
}

pub fn valid_hhmm(s: &str) -> bool {
    let mut parts = s.split(':');
    let (Some(h), Some(m), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if h.len() != 2 || m.len() != 2 {
        return false;
    }
    let (Ok(h), Ok(m)) = (h.parse::<u32>(), m.parse::<u32>()) else {
        return false;
    };
    h < 24 && m < 60
}

/// 校验班次：weekday 1..=7、HH:MM、start<end，同一 weekday 内按时间升序互不重叠。
fn validate_shifts(shifts: &[Shift], code: &str) -> AppResult<()> {
    let err = |msg: &str| {
        if code == "15_006_SHIFT" {
            ApiError::conflict(code, msg)
        } else {
            ApiError::state_conflict(code, msg)
        }
    };
    for s in shifts {
        if !(1..=7).contains(&s.weekday)
            || !valid_hhmm(&s.start)
            || !valid_hhmm(&s.end)
            || s.start >= s.end
        {
            return Err(err("班次时间格式或区间非法"));
        }
    }
    for weekday in 1..=7 {
        let mut day: Vec<&Shift> = shifts.iter().filter(|s| s.weekday == weekday).collect();
        day.sort_by(|a, b| a.start.cmp(&b.start));
        for pair in day.windows(2) {
            if pair[1].start < pair[0].end {
                return Err(err("班次时间重叠"));
            }
        }
    }
    Ok(())
}

pub async fn create_calendar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateCalendar,
) -> AppResult<(Uuid, i32)> {
    require_len("code", &input.code, 1, 48)?;
    require_len("timezone", &input.timezone, 1, 64)?;
    if !valid_timezone(&input.timezone) {
        return Err(ApiError::invalid_field("timezone", "时区不合法"));
    }
    if input.shifts.is_empty() {
        return Err(ApiError::invalid_field("shifts", "至少需要一条班次"));
    }
    validate_shifts(&input.shifts, "15_006_SHIFT")?;
    let prev = sqlx::query_as::<_, (Uuid, i32)>(
        "SELECT id, revision FROM sys_calendar WHERE code = $1 ORDER BY revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(input.code.trim())
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let revision = prev.as_ref().map(|(_, r)| r + 1).unwrap_or(1);
    let week_plan = serde_json::to_value(&input.shifts).map_err(ApiError::internal)?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_calendar (code, revision, timezone, week_plan, valid_from, based_on, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.timezone.trim())
    .bind(&week_plan)
    .bind(input.valid_from)
    .bind(prev.as_ref().map(|(id, _)| *id))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // G19：旧版本锁定，新版本复制既有例外日（保留既有时限）
    let mut copied = 0i64;
    if let Some((prev_id, _)) = prev {
        sqlx::query(
            "UPDATE sys_calendar SET locked = true, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(prev_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        copied = sqlx::query(
            r#"
            INSERT INTO sys_calendar_day (calendar_id, work_date, is_workday, shifts, reason, created_at, updated_at)
            SELECT $1, work_date, is_workday, shifts, reason, $3, $3
            FROM sys_calendar_day WHERE calendar_id = $2
            "#,
        )
        .bind(id)
        .bind(prev_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .rows_affected() as i64;
    }
    write_audit(
        tx,
        ctx,
        "sys_calendar.create",
        "sys_calendar",
        Some(id),
        None,
        Some(json!({
            "code": input.code.trim(),
            "revision": revision,
            "timezone": input.timezone.trim(),
            "valid_from": input.valid_from,
            "shifts": input.shifts,
            "based_on": prev.map(|(pid, _)| pid),
            "copied_exceptions": copied
        })),
    )
    .await?;
    Ok((id, revision))
}

pub async fn set_calendar_exception(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    calendar_id: Uuid,
    if_match: Option<&str>,
    input: &CalendarException,
) -> AppResult<Value> {
    require_len("reason", &input.reason, 1, 180)?;
    let cal = sqlx::query_as::<_, (i64, bool)>(
        "SELECT row_version, locked FROM sys_calendar WHERE id = $1 FOR UPDATE",
    )
    .bind(calendar_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if cal.1 {
        return Err(ApiError::guard("15_129_CALENDAR_LOCKED", "版本锁定"));
    }
    check_if_match(if_match, cal.0)?;
    if !input.is_workday {
        if input.shifts.as_ref().is_some_and(|s| !s.is_empty()) {
            return Err(ApiError::state_conflict(
                "15_129_SHIFT_INVALID",
                "休息日无班次",
            ));
        }
    } else {
        let Some(shifts) = input.shifts.as_ref() else {
            return Err(ApiError::state_conflict(
                "15_129_SHIFT_INVALID",
                "工作日必须提供班次",
            ));
        };
        if shifts.is_empty() {
            return Err(ApiError::state_conflict(
                "15_129_SHIFT_INVALID",
                "工作日必须提供班次",
            ));
        }
        validate_shifts(shifts, "15_129_SHIFT_INVALID")?;
    }
    let shifts_json = match &input.shifts {
        Some(s) => Some(serde_json::to_value(s).map_err(ApiError::internal)?),
        None => None,
    };
    let existing = sqlx::query_as::<_, (Uuid, bool, Value, i64)>(
        "SELECT id, is_workday, shifts, row_version FROM sys_calendar_day WHERE calendar_id = $1 AND work_date = $2 FOR UPDATE",
    )
    .bind(calendar_id)
    .bind(input.work_date)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (day_id, day_version, before) = match existing {
        Some((id, is_workday, prev_shifts, rv)) => {
            let new_version = rv + 1;
            sqlx::query(
                "UPDATE sys_calendar_day SET is_workday = $2, shifts = $3, reason = $4, updated_at = $5, row_version = $6 WHERE id = $1",
            )
            .bind(id)
            .bind(input.is_workday)
            .bind(&shifts_json)
            .bind(input.reason.trim())
            .bind(ctx.now)
            .bind(new_version)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (
                id,
                new_version,
                Some(json!({
                    "is_workday": is_workday,
                    "shifts": prev_shifts,
                    "reason": input.reason.trim()
                })),
            )
        }
        None => {
            let id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO sys_calendar_day (calendar_id, work_date, is_workday, shifts, reason, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $6, $6)
                RETURNING id
                "#,
            )
            .bind(calendar_id)
            .bind(input.work_date)
            .bind(input.is_workday)
            .bind(&shifts_json)
            .bind(input.reason.trim())
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (id, 1, None)
        }
    };
    let new_cal_version = cal.0 + 1;
    sqlx::query("UPDATE sys_calendar SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(calendar_id)
        .bind(ctx.now)
        .bind(new_cal_version)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "sys_calendar.exception",
        "sys_calendar_day",
        Some(day_id),
        before,
        Some(json!({
            "calendar_id": calendar_id,
            "work_date": input.work_date,
            "is_workday": input.is_workday,
            "shifts": shifts_json,
            "reason": input.reason.trim()
        })),
    )
    .await?;
    Ok(json!({
        "id": day_id,
        "work_date": input.work_date,
        "row_version": day_version
    }))
}

// ---------------------------------------------------------------------------
// 企业初始化档案
// ---------------------------------------------------------------------------

pub async fn save_profile(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CompanyProfile,
) -> AppResult<Value> {
    require_len("brand", &input.brand, 1, 120)?;
    require_len("timezone", &input.timezone, 1, 64)?;
    if !valid_timezone(&input.timezone) {
        return Err(ApiError::invalid_field("timezone", "时区不合法"));
    }
    if input.locale != "zh-CN" {
        return Err(ApiError::invalid_field("locale", "一期仅支持 zh-CN"));
    }
    if input.currency != "CNY" {
        return Err(ApiError::invalid_field("currency", "一期仅支持 CNY"));
    }
    let entity_active: Option<bool> =
        sqlx::query_scalar("SELECT active FROM sys_entity WHERE id = $1")
            .bind(input.default_entity_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if entity_active != Some(true) {
        return Err(ApiError::state_conflict(
            "15_128_ENTITY_INVALID",
            "默认主体无效或已停用",
        ));
    }
    if let Some(logo_id) = input.logo_id {
        let file = sqlx::query_as::<_, (String, Option<Uuid>)>(
            "SELECT status, owner_id FROM sys_file WHERE id = $1",
        )
        .bind(logo_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        match file {
            Some((status, owner))
                if status == "ready" && owner == Some(ctx.principal.account_id) => {}
            _ => {
                return Err(ApiError::invalid_field(
                    "logo_id",
                    "标识文件不可用或归属不符",
                ));
            }
        }
    }
    let existing = sqlx::query_as::<_, (Uuid, String, String, String, String, i64, Option<Uuid>, Option<DateTime<Utc>>)>(
        "SELECT id, brand, timezone, locale, currency, row_version, logo_id, ready_at FROM sys_profile ORDER BY created_at ASC LIMIT 1 FOR UPDATE",
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (id, version, before, after, ready_at) = match existing {
        Some((id, brand, tz, locale, currency, rv, logo_id, ready_at)) => {
            if input.expected_version != rv {
                return Err(ApiError::conflict("15_128_PROFILE_CHANGED", "档案版本冲突"));
            }
            let new_version = rv + 1;
            let new_logo = input.logo_id.or(logo_id);
            // 必备项齐全（主体、品牌、时区、语言、币种）→ 首次记录 ready_at，后续保留原值
            let new_ready_at = ready_at.unwrap_or(ctx.now);
            sqlx::query(
                r#"
                UPDATE sys_profile
                SET default_entity_id = $2, brand = $3, logo_id = $4,
                    timezone = $5, locale = $6, currency = $7,
                    ready_at = $8, updated_at = $9, row_version = $10
                WHERE id = $1
                "#,
            )
            .bind(id)
            .bind(input.default_entity_id)
            .bind(input.brand.trim())
            .bind(new_logo)
            .bind(input.timezone.trim())
            .bind(&input.locale)
            .bind(&input.currency)
            .bind(new_ready_at)
            .bind(ctx.now)
            .bind(new_version)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (
                id,
                new_version,
                Some(json!({
                    "brand": brand, "timezone": tz, "locale": locale, "currency": currency, "logo_id": logo_id
                })),
                Some(json!({
                    "brand": input.brand.trim(),
                    "timezone": input.timezone.trim(),
                    "locale": input.locale,
                    "currency": input.currency,
                    "logo_id": new_logo,
                    "default_entity_id": input.default_entity_id
                })),
                new_ready_at,
            )
        }
        None => {
            if input.expected_version != 0 {
                return Err(ApiError::conflict("15_128_PROFILE_CHANGED", "档案版本冲突"));
            }
            let id: Uuid = sqlx::query_scalar(
                r#"
                INSERT INTO sys_profile
                    (instance_key, default_entity_id, brand, logo_id, timezone, locale, currency, ready_at, created_at, updated_at)
                VALUES ('default', $1, $2, $3, $4, $5, $6, $7, $7, $7)
                RETURNING id
                "#,
            )
            .bind(input.default_entity_id)
            .bind(input.brand.trim())
            .bind(input.logo_id)
            .bind(input.timezone.trim())
            .bind(&input.locale)
            .bind(&input.currency)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (
                id,
                1,
                None,
                Some(json!({
                    "brand": input.brand.trim(),
                    "timezone": input.timezone.trim(),
                    "locale": input.locale,
                    "currency": input.currency,
                    "logo_id": input.logo_id,
                    "default_entity_id": input.default_entity_id
                })),
                ctx.now,
            )
        }
    };
    write_audit(
        tx,
        ctx,
        "sys_profile.save",
        "sys_profile",
        Some(id),
        before,
        after,
    )
    .await?;
    Ok(json!({
        "id": id,
        "ready_at": format_beijing(ready_at),
        "row_version": version
    }))
}

// ---------------------------------------------------------------------------
// Worker：配置版本到期/生效自动流转（SM1505-1-A03/A04/A05）
// ---------------------------------------------------------------------------

async fn setting_audit_scope(
    tx: &mut Transaction<'_, Postgres>,
    setting_id: Uuid,
) -> (Option<Uuid>, Option<Uuid>) {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT scope_type, scope_key FROM sys_setting WHERE id = $1")
            .bind(setting_id)
            .fetch_optional(&mut **tx)
            .await
            .ok()
            .flatten();
    match row {
        Some((st, key)) if st == "site" => (Uuid::parse_str(&key).ok(), None),
        Some((st, key)) if st == "entity" => (None, Uuid::parse_str(&key).ok()),
        _ => (None, None),
    }
}

pub async fn run_due_setting_transitions(
    pool: &PgPool,
    now: DateTime<Utc>,
) -> AppResult<Vec<Uuid>> {
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    let mut changed = Vec::new();

    // 1) 先处理到期失效：scheduled/active 且 ends_at <= now
    let expiring = sqlx::query_as::<_, (Uuid, String, i32)>(
        r#"
        SELECT id, state, revision FROM sys_setting
        WHERE state IN ('scheduled', 'active') AND ends_at IS NOT NULL AND ends_at <= $1
        ORDER BY ends_at ASC, id ASC
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    for (id, state, revision) in expiring {
        let code = if state == "scheduled" {
            "SM1505-1-A04"
        } else {
            "SM1505-1-A05"
        };
        let Some(transition) = find_transition(&SM1505_1, &state, code) else {
            continue;
        };
        sqlx::query(
            "UPDATE sys_setting SET state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(transition.to)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        let (site_id, entity_id) = setting_audit_scope(&mut tx, id).await;
        let event = AuditEvent::allow(
            format!("worker:setting:{id}"),
            "system:worker",
            "sys_setting.transition",
            "sys_setting",
            Some(id),
            Some(json!({
                "before": {"state": state},
                "after": {"state": transition.to, "action_code": transition.code, "revision": revision}
            })),
            now,
        )
        .with_reason("配置版本到期")
        .with_origin("worker")
        .with_scope(site_id, entity_id, None);
        audit::write_tx(&mut tx, &event)
            .await
            .map_err(ApiError::internal)?;
        changed.push(id);
    }

    // 2) 再处理到达生效：scheduled 且 starts_at <= now 且未结束
    let activating = sqlx::query_as::<_, (Uuid, String, i32)>(
        r#"
        SELECT id, state, revision FROM sys_setting
        WHERE state = 'scheduled' AND starts_at <= $1
          AND (ends_at IS NULL OR ends_at > $1)
        ORDER BY starts_at ASC, id ASC
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    for (id, state, revision) in activating {
        let Some(transition) = find_transition(&SM1505_1, &state, "SM1505-1-A03") else {
            continue;
        };
        // SM1505-1-A03：结束同键同范围旧生效版本并切换（不再跳过）
        let olds: Vec<(Uuid, i32)> = sqlx::query_as(
            r#"
            SELECT s2.id, s2.revision FROM sys_setting s2, sys_setting s1
            WHERE s1.id = $1
              AND s2.id <> s1.id
              AND s2.param_key = s1.param_key
              AND s2.scope_type = s1.scope_type
              AND s2.scope_key = s1.scope_key
              AND s2.state = 'active'
            ORDER BY s2.revision ASC
            FOR UPDATE OF s2
            "#,
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        let (site_id, entity_id) = setting_audit_scope(&mut tx, id).await;
        for (old_id, old_revision) in olds {
            let Some(expire) = find_transition(&SM1505_1, "active", "SM1505-1-A05") else {
                continue;
            };
            sqlx::query(
                "UPDATE sys_setting SET state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(old_id)
            .bind(expire.to)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            let event = AuditEvent::allow(
                format!("worker:setting:{old_id}"),
                "system:worker",
                "sys_setting.transition",
                "sys_setting",
                Some(old_id),
                Some(json!({
                    "before": {"state": "active"},
                    "after": {
                        "state": expire.to,
                        "action_code": expire.code,
                        "revision": old_revision,
                        "replaced_by": id
                    }
                })),
                now,
            )
            .with_reason("结束旧版并切换")
            .with_origin("worker")
            .with_scope(site_id, entity_id, None);
            audit::write_tx(&mut tx, &event)
                .await
                .map_err(ApiError::internal)?;
            changed.push(old_id);
        }
        sqlx::query(
            "UPDATE sys_setting SET state = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(transition.to)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        let event = AuditEvent::allow(
            format!("worker:setting:{id}"),
            "system:worker",
            "sys_setting.transition",
            "sys_setting",
            Some(id),
            Some(json!({
                "before": {"state": state},
                "after": {"state": transition.to, "action_code": transition.code, "revision": revision}
            })),
            now,
        )
        .with_reason("配置版本到达生效")
        .with_origin("worker")
        .with_scope(site_id, entity_id, None);
        audit::write_tx(&mut tx, &event)
            .await
            .map_err(ApiError::internal)?;
        changed.push(id);
    }

    tx.commit().await.map_err(ApiError::internal)?;
    Ok(changed)
}
