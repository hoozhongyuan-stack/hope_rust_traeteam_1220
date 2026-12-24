use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal, find_transition, format_beijing};
use hope_db::audit::{self, AuditEvent};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::models::{
    CalendarException, CompanyProfile, CreateCalendar, CreateDictItem, CreateEntity,
    SettingPreview, SettingSubmit, UpdateDictItem,
};
use crate::state::{SM1501_1, SM1505_1, SM1510_1};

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
    .with_origin(ctx.origin);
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
        INSERT INTO sys_entity (code, name, legal_no, billing, active, created_at, updated_at)
        VALUES ($1, $2, $3, '{}'::jsonb, true, $4, $4)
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
    write_audit(
        tx,
        ctx,
        "sys_entity.create",
        "sys_entity",
        Some(id),
        None,
        Some(json!({"code": input.code.trim(), "name": input.name.trim(), "active": true})),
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
    let history_id = write_audit(
        tx,
        ctx,
        "sys_entity.transition",
        "sys_entity",
        Some(id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "action_code": transition.code})),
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
// 参数版本（sys_setting）
// ---------------------------------------------------------------------------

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

fn approval_required(param_key: &str) -> bool {
    matches!(
        param_key,
        "finance.bank_account"
            | "security.login_methods"
            | "security.mfa_required"
            | "data.export_scope"
            | "restore.source"
    )
}

pub async fn preview_setting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &SettingPreview,
) -> AppResult<Value> {
    require_len("param_key", &input.param_key, 1, 96)?;
    require_len("scope_key", &input.scope_key, 1, 80)?;
    if !input.value.is_object() {
        return Err(ApiError::invalid_field("value", "value 必须为对象"));
    }
    let scope_type = infer_scope_type(tx, input.scope_key.trim()).await?;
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
    let approval = approval_required(input.param_key.trim());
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
    write_audit(
        tx,
        ctx,
        "sys_setting.preview",
        "sys_setting",
        Some(id),
        current.as_ref().map(|(_, v)| json!({"value": v})),
        Some(json!({
            "param_key": input.param_key.trim(),
            "scope_type": scope_type,
            "scope_key": input.scope_key.trim(),
            "revision": revision,
            "value": input.value,
            "state": "draft"
        })),
    )
    .await?;
    Ok(json!({
        "preview_id": id,
        "id": id,
        "revision": revision,
        "scope_type": scope_type,
        "impact_ids": impact_ids,
        "approval_required": approval,
        "before": current.as_ref().map(|(_, v)| v),
        "after": input.value,
    }))
}

pub async fn submit_setting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &SettingSubmit,
) -> AppResult<Value> {
    let row = sqlx::query_as::<_, (String, i32, String, i64)>(
        "SELECT state, revision, param_key, row_version FROM sys_setting WHERE id = $1 FOR UPDATE",
    )
    .bind(input.preview_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    let transition = find_transition(&SM1505_1, &row.0, "SM1505-1-A01")
        .ok_or_else(|| ApiError::state_conflict("15_046_STATE", "当前状态无适用状态转换"))?;
    if approval_required(&row.2) && input.approval_id.is_none() {
        return Err(ApiError::guard(
            "15_046_GUARD",
            "重大变更需另一名有权人员复核",
        ));
    }
    let new_version = row.3 + 1;
    sqlx::query(
        "UPDATE sys_setting SET state = $2, approval_id = COALESCE($3, approval_id), updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(input.preview_id)
    .bind(transition.to)
    .bind(input.approval_id)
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
        Some(input.preview_id),
        Some(json!({"state": row.0})),
        Some(json!({"state": transition.to, "action_code": transition.code, "approval_id": input.approval_id})),
    )
    .await?;
    Ok(json!({
        "id": input.preview_id,
        "revision": row.1,
        "state": transition.to,
        "row_version": new_version,
        "action_code": transition.code,
        "history_id": history_id
    }))
}

pub async fn cancel_setting(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<Value> {
    require_len("reason", reason, 1, 500)?;
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, row_version FROM sys_setting WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(if_match, row.1)?;
    let transition = find_transition(&SM1505_1, &row.0, "SM1505-1-A02")
        .ok_or_else(|| ApiError::state_conflict("15_047_STATE", "当前状态无适用状态转换"))?;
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
        Some(json!({"state": transition.to, "action_code": transition.code, "reason": reason})),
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
        Some(json!({"active": new_active, "action_code": transition.code})),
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

pub async fn create_calendar(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateCalendar,
) -> AppResult<(Uuid, i32)> {
    require_len("code", &input.code, 1, 48)?;
    require_len("timezone", &input.timezone, 1, 64)?;
    if input.shifts.is_empty() {
        return Err(ApiError::invalid_field("shifts", "至少需要一条班次"));
    }
    for s in &input.shifts {
        if !(1..=7).contains(&s.weekday) {
            return Err(ApiError::invalid_field(
                "shifts.weekday",
                "weekday 需在 1..=7",
            ));
        }
        if !valid_hhmm(&s.start) || !valid_hhmm(&s.end) || s.start >= s.end {
            return Err(ApiError::invalid_field("shifts", "班次时间格式或区间非法"));
        }
    }
    let revision: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM sys_calendar WHERE code = $1",
    )
    .bind(input.code.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let week_plan = serde_json::to_value(&input.shifts).map_err(ApiError::internal)?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO sys_calendar (code, revision, timezone, week_plan, valid_from, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $6)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(revision)
    .bind(input.timezone.trim())
    .bind(&week_plan)
    .bind(input.valid_from)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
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
            "shifts": input.shifts.len()
        })),
    )
    .await?;
    Ok((id, revision))
}

fn valid_hhmm(s: &str) -> bool {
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

pub async fn set_calendar_exception(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    calendar_id: Uuid,
    if_match: Option<&str>,
    input: &CalendarException,
) -> AppResult<Value> {
    require_len("reason", &input.reason, 1, 180)?;
    let cal = sqlx::query_as::<_, (i64,)>(
        "SELECT row_version FROM sys_calendar WHERE id = $1 FOR UPDATE",
    )
    .bind(calendar_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(if_match, cal.0)?;
    if input.is_workday && input.shifts.as_ref().is_none_or(|s| s.is_empty()) {
        return Err(ApiError::invalid_field("shifts", "工作日例外必须提供班次"));
    }
    if let Some(shifts) = &input.shifts {
        for s in shifts {
            if !valid_hhmm(&s.start) || !valid_hhmm(&s.end) || s.start >= s.end {
                return Err(ApiError::invalid_field("shifts", "班次时间格式或区间非法"));
            }
        }
    }
    let shifts_json = match &input.shifts {
        Some(s) => Some(serde_json::to_value(s).map_err(ApiError::internal)?),
        None => None,
    };
    let existing = sqlx::query_as::<_, (Uuid, bool, i64)>(
        "SELECT id, is_workday, row_version FROM sys_calendar_day WHERE calendar_id = $1 AND work_date = $2 FOR UPDATE",
    )
    .bind(calendar_id)
    .bind(input.work_date)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (day_id, day_version, before) = match existing {
        Some((id, is_workday, rv)) => {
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
            (id, new_version, Some(json!({"is_workday": is_workday})))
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
        return Err(ApiError::invalid_field(
            "default_entity_id",
            "默认主体无效或已停用",
        ));
    }
    let existing = sqlx::query_as::<_, (Uuid, String, String, String, String, i64)>(
        "SELECT id, brand, timezone, locale, currency, row_version FROM sys_profile ORDER BY created_at ASC LIMIT 1 FOR UPDATE",
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (id, version, before, after) = match existing {
        Some((id, brand, tz, locale, currency, rv)) => {
            if input.expected_version != rv {
                return Err(ApiError::stale_version());
            }
            let new_version = rv + 1;
            sqlx::query(
                r#"
                UPDATE sys_profile
                SET default_entity_id = $2, brand = $3, logo_id = COALESCE($4, logo_id),
                    timezone = $5, locale = $6, currency = $7,
                    ready_at = COALESCE(ready_at, $8), updated_at = $8, row_version = $9
                WHERE id = $1
                "#,
            )
            .bind(id)
            .bind(input.default_entity_id)
            .bind(input.brand.trim())
            .bind(input.logo_id)
            .bind(input.timezone.trim())
            .bind(&input.locale)
            .bind(&input.currency)
            .bind(ctx.now)
            .bind(new_version)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            (
                id,
                new_version,
                Some(json!({
                    "brand": brand, "timezone": tz, "locale": locale, "currency": currency
                })),
                Some(json!({
                    "brand": input.brand.trim(),
                    "timezone": input.timezone.trim(),
                    "locale": input.locale,
                    "currency": input.currency,
                    "default_entity_id": input.default_entity_id
                })),
            )
        }
        None => {
            if input.expected_version != 0 {
                return Err(ApiError::stale_version());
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
                    "default_entity_id": input.default_entity_id
                })),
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
        "ready_at": format_beijing(ctx.now),
        "row_version": version
    }))
}

// ---------------------------------------------------------------------------
// Worker：配置版本到期/生效自动流转（SM1505-1-A03/A04/A05）
// ---------------------------------------------------------------------------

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
        .with_origin("worker");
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
        // 若同键已有生效版本且未结束，则跳过并记录错误，避免覆盖生效配置。
        let conflict: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM sys_setting s2, sys_setting s1
                WHERE s1.id = $1
                  AND s2.id <> s1.id
                  AND s2.param_key = s1.param_key
                  AND s2.scope_type = s1.scope_type
                  AND s2.scope_key = s1.scope_key
                  AND s2.state = 'active'
            )
            "#,
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        if conflict {
            tracing::warn!(setting_id = %id, "skip activating setting: another active version exists");
            continue;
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
        .with_origin("worker");
        audit::write_tx(&mut tx, &event)
            .await
            .map_err(ApiError::internal)?;
        changed.push(id);
    }

    tx.commit().await.map_err(ApiError::internal)?;
    Ok(changed)
}
