use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult, ScopeKind, find_transition, today_beijing};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::auth::{hash_password, hash_token, issue_challenge_token};
use crate::models::{
    AssignHead, CompletePassword, CreateAccount, CreateAssignment, CreateBinding, CreateDept,
    CreateEmployee, CreateHandover, CreatePosition, CreateRole, CreateRule, PositionRoles,
    ReassignItem, TransitionOutcome, UpdateDept, UpdateEmployee, UpdateRole,
};
use crate::service::{WriteCtx, check_if_match, require_len, write_audit, write_policy_event};
use crate::state::{SM0901_1, SM0903_1, SM0905_1, SM0907_1, SM0908_1, SM0909_1, SM0916_1};

fn require_reason(reason: &str) -> AppResult<()> {
    require_len("reason", reason, 1, 500)
}

// ---------------------------------------------------------------------------
// 部门 / 岗位
// ---------------------------------------------------------------------------

pub async fn create_dept(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateDept,
) -> AppResult<Uuid> {
    require_len("code", &input.code, 1, 40)?;
    require_len("name", &input.name, 1, 120)?;
    if let Some(parent_id) = input.parent_id {
        let parent_state: Option<String> =
            sqlx::query_scalar("SELECT state FROM org_dept WHERE id = $1")
                .bind(parent_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        match parent_state.as_deref() {
            Some("active") => {}
            Some(_) => return Err(ApiError::invalid_field("parent_id", "上级部门未启用")),
            None => return Err(ApiError::invalid_field("parent_id", "上级部门不存在")),
        }
    }
    if let Some(entity_id) = input.entity_id {
        let active: Option<bool> =
            sqlx::query_scalar("SELECT active FROM sys_entity WHERE id = $1")
                .bind(entity_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        match active {
            Some(true) => {}
            Some(false) => return Err(ApiError::invalid_field("entity_id", "签约主体已停用")),
            None => return Err(ApiError::invalid_field("entity_id", "签约主体不存在")),
        }
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_dept WHERE code = $1)")
        .bind(input.code.trim())
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("09_001_DEPT_CODE", "部门编码冲突"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO org_dept (code, name, parent_id, entity_id, sort, state, effective_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, 0, 'active', $5, $5, $5)
        RETURNING id
        "#,
    )
    .bind(input.code.trim())
    .bind(input.name.trim())
    .bind(input.parent_id)
    .bind(input.entity_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_dept.create",
        "org_dept",
        Some(id),
        None,
        Some(json!({
            "code": input.code.trim(),
            "name": input.name.trim(),
            "parent_id": input.parent_id,
            "entity_id": input.entity_id,
            "state": "active"
        })),
    )
    .await?;
    Ok(id)
}

pub async fn update_dept(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdateDept,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (String, i32, Option<Uuid>, i64)>(
        "SELECT name, sort, entity_id, row_version FROM org_dept WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.3)?;
    let new_name = match &input.name {
        Some(name) => {
            require_len("name", name, 1, 120)?;
            name.trim().to_string()
        }
        None => row.0.clone(),
    };
    let new_sort = input.sort.unwrap_or(row.1);
    let new_entity = input.entity_id.or(row.2);
    if let Some(entity_id) = input.entity_id {
        let active: Option<bool> =
            sqlx::query_scalar("SELECT active FROM sys_entity WHERE id = $1")
                .bind(entity_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if active != Some(true) {
            return Err(ApiError::invalid_field("entity_id", "签约主体不可用"));
        }
    }
    let new_version = row.3 + 1;
    sqlx::query(
        "UPDATE org_dept SET name = $2, sort = $3, entity_id = $4, updated_at = $5, row_version = $6 WHERE id = $1",
    )
    .bind(id)
    .bind(&new_name)
    .bind(new_sort)
    .bind(new_entity)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_dept.update",
        "org_dept",
        Some(id),
        Some(json!({"name": row.0, "sort": row.1, "entity_id": row.2})),
        Some(json!({"name": new_name, "sort": new_sort, "entity_id": new_entity})),
    )
    .await?;
    Ok((id, new_version))
}

pub async fn reparent_dept(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    new_parent: Option<Uuid>,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (Option<Uuid>, i64)>(
        "SELECT parent_id, row_version FROM org_dept WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    if let Some(parent_id) = new_parent {
        if parent_id == id {
            return Err(ApiError::invalid_field("parent_id", "不能挂到自身"));
        }
        let parent_state: Option<String> =
            sqlx::query_scalar("SELECT state FROM org_dept WHERE id = $1")
                .bind(parent_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        match parent_state.as_deref() {
            Some("active") => {}
            Some(_) => return Err(ApiError::invalid_field("parent_id", "上级部门未启用")),
            None => return Err(ApiError::invalid_field("parent_id", "上级部门不存在")),
        }
        let is_descendant: bool = sqlx::query_scalar(
            r#"
            WITH RECURSIVE sub AS (
                SELECT id FROM org_dept WHERE id = $1
                UNION ALL
                SELECT d.id FROM org_dept d JOIN sub s ON d.parent_id = s.id
            )
            SELECT EXISTS (SELECT 1 FROM sub WHERE id = $2)
            "#,
        )
        .bind(id)
        .bind(parent_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if is_descendant {
            return Err(ApiError::guard("09_002_CYCLE", "禁止挂到自身或下级部门"));
        }
    }
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE org_dept SET parent_id = $2, updated_at = $3, row_version = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(new_parent)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_dept.reparent",
        "org_dept",
        Some(id),
        Some(json!({"parent_id": row.0})),
        Some(json!({"parent_id": new_parent})),
    )
    .await?;
    Ok((id, new_version))
}

pub async fn set_head(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    dept_id: Uuid,
    input: &AssignHead,
) -> AppResult<Uuid> {
    let dept_state: Option<String> = sqlx::query_scalar("SELECT state FROM org_dept WHERE id = $1")
        .bind(dept_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if dept_state.as_deref() != Some("active") {
        return Err(ApiError::invalid_field("dept_id", "部门不存在或未启用"));
    }
    let emp_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
            .bind(input.employee_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !matches!(emp_state.as_deref(), Some("active") | Some("leave")) {
        return Err(ApiError::invalid_field("employee_id", "负责员工无效"));
    }
    if !matches!(input.kind.as_str(), "head" | "acting") {
        return Err(ApiError::invalid_field(
            "kind",
            "kind 仅允许 head 或 acting",
        ));
    }
    if input.kind == "acting" && input.ends_at.is_none() {
        return Err(ApiError::invalid_field("ends_at", "代管必须填写截止时间"));
    }
    if let Some(ends) = input.ends_at
        && ends <= input.starts_at
    {
        return Err(ApiError::invalid_field(
            "ends_at",
            "截止时间必须晚于开始时间",
        ));
    }
    if input.kind == "head" {
        let overlap: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM org_head
                WHERE dept_id = $1 AND kind = 'head'
                  AND starts_at < COALESCE($3::timestamptz, 'infinity'::timestamptz)
                  AND COALESCE(ends_at, 'infinity'::timestamptz) > $2
            )
            "#,
        )
        .bind(dept_id)
        .bind(input.starts_at)
        .bind(input.ends_at)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if overlap {
            return Err(ApiError::guard("09_003_HEAD_OVERLAP", "主负责人任期重叠"));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO org_head (dept_id, employee_id, kind, starts_at, ends_at, reason, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
        RETURNING id
        "#,
    )
    .bind(dept_id)
    .bind(input.employee_id)
    .bind(&input.kind)
    .bind(input.starts_at)
    .bind(input.ends_at)
    .bind(&input.reason)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_dept.head",
        "org_head",
        Some(id),
        None,
        Some(json!({
            "dept_id": dept_id,
            "employee_id": input.employee_id,
            "kind": input.kind,
            "starts_at": input.starts_at,
            "ends_at": input.ends_at
        })),
    )
    .await?;
    Ok(id)
}

pub async fn create_position(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreatePosition,
) -> AppResult<Uuid> {
    require_len("code", &input.code, 1, 40)?;
    require_len("name", &input.name, 1, 100)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_position WHERE code = $1)")
            .bind(input.code.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("09_004_POSITION_CODE", "岗位编码冲突"));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO org_position (code, name, duty, active, created_at, updated_at) VALUES ($1, $2, $3, true, $4, $4) RETURNING id",
    )
    .bind(input.code.trim())
    .bind(input.name.trim())
    .bind(&input.duty)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_position.create",
        "org_position",
        Some(id),
        None,
        Some(json!({"code": input.code.trim(), "name": input.name.trim(), "active": true})),
    )
    .await?;
    Ok(id)
}

pub async fn transition_position(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (bool, i64)>(
        "SELECT active, row_version FROM org_position WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let current = if row.0 { "true" } else { "false" };
    let transition = find_transition(&SM0903_1, current, action_code)
        .ok_or_else(|| ApiError::state_conflict("09_040_STATE", "当前状态无适用状态转换"))?;
    if transition.to == "false" {
        let active_assignments: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM org_assignment WHERE position_id = $1 AND (ends_at IS NULL OR ends_at > $2)",
        )
        .bind(id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if active_assignments > 0 {
            return Err(ApiError::guard(
                "09_040_GUARD",
                "岗位仍有在岗任职，需先迁移",
            ));
        }
    }
    let new_active = transition.to == "true";
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE org_position SET active = $2, updated_at = $3, row_version = $4 WHERE id = $1",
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
        "org_position.transition",
        "org_position",
        Some(id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id,
        state: json!(new_active),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

pub async fn update_position_roles(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    position_id: Uuid,
    if_match: Option<&str>,
    input: &PositionRoles,
) -> AppResult<Value> {
    let pos = sqlx::query_as::<_, (i64, bool)>(
        "SELECT row_version, active FROM org_position WHERE id = $1 FOR UPDATE",
    )
    .bind(position_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, pos.0)?;
    if !pos.1 {
        return Err(ApiError::state_conflict("09_085_STATE", "岗位已停用"));
    }
    let dept_state: Option<String> = sqlx::query_scalar("SELECT state FROM org_dept WHERE id = $1")
        .bind(input.dept_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if dept_state.as_deref() != Some("active") {
        return Err(ApiError::invalid_field("dept_id", "部门不存在或未启用"));
    }
    let mut sensitive_ids = Vec::new();
    for role_id in &input.role_ids {
        let role: Option<(String, bool, String)> =
            sqlx::query_as("SELECT code, active, realm FROM iam_role WHERE id = $1")
                .bind(role_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        let Some((code, active, realm)) = role else {
            return Err(ApiError::invalid_field("role_ids", "角色不存在"));
        };
        if !active || realm != "staff" {
            return Err(ApiError::invalid_field("role_ids", "角色不可用"));
        }
        if code == "org_admin" {
            sensitive_ids.push(*role_id);
        }
    }
    let prior: Vec<Uuid> = sqlx::query_scalar(
        "SELECT role_id FROM org_position_role WHERE dept_id = $1 AND position_id = $2 ORDER BY role_id",
    )
    .bind(input.dept_id)
    .bind(position_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query("DELETE FROM org_position_role WHERE dept_id = $1 AND position_id = $2")
        .bind(input.dept_id)
        .bind(position_id)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    for role_id in &input.role_ids {
        let sensitive = sensitive_ids.contains(role_id);
        sqlx::query(
            r#"
            INSERT INTO org_position_role (dept_id, position_id, role_id, sensitive, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $5)
            ON CONFLICT (dept_id, position_id, role_id) DO UPDATE SET sensitive = EXCLUDED.sensitive, updated_at = EXCLUDED.updated_at
            "#,
        )
        .bind(input.dept_id)
        .bind(position_id)
        .bind(role_id)
        .bind(sensitive)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let new_version = pos.0 + 1;
    sqlx::query("UPDATE org_position SET updated_at = $2, row_version = $3 WHERE id = $1")
        .bind(position_id)
        .bind(ctx.now)
        .bind(new_version)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_position.config_roles",
        "org_position",
        Some(position_id),
        Some(json!({"dept_id": input.dept_id, "role_ids": prior})),
        Some(json!({"dept_id": input.dept_id, "role_ids": input.role_ids, "sensitive_ids": sensitive_ids})),
    )
    .await?;
    Ok(json!({
        "role_ids": input.role_ids,
        "sensitive_ids": sensitive_ids,
        "row_version": new_version
    }))
}

pub async fn transition_dept(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, row_version FROM org_dept WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let transition = find_transition(&SM0901_1, &row.0, action_code)
        .ok_or_else(|| ApiError::state_conflict("09_038_STATE", "当前状态无适用状态转换"))?;
    if transition.to == "disabled" {
        let children: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM org_dept WHERE parent_id = $1 AND state = 'active'",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let assignments: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM org_assignment WHERE dept_id = $1 AND (ends_at IS NULL OR ends_at > $2)",
        )
        .bind(id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if children > 0 || assignments > 0 {
            return Err(ApiError::guard(
                "09_038_GUARD",
                "子部门、在任人员或引用规则尚未迁移",
            ));
        }
    } else if let Some(parent_id) =
        sqlx::query_scalar::<_, Option<Uuid>>("SELECT parent_id FROM org_dept WHERE id = $1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?
    {
        let parent_state: Option<String> =
            sqlx::query_scalar("SELECT state FROM org_dept WHERE id = $1")
                .bind(parent_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        if parent_state.as_deref() != Some("active") {
            return Err(ApiError::guard("09_039_GUARD", "上级部门不可用"));
        }
    }
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE org_dept SET state = $2, ended_at = CASE WHEN $2 = 'disabled' THEN $3 ELSE NULL END, updated_at = $3, row_version = $4 WHERE id = $1",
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
        "org_dept.transition",
        "org_dept",
        Some(id),
        Some(json!({"state": row.0})),
        Some(json!({"state": transition.to, "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id,
        state: json!(transition.to),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

// ---------------------------------------------------------------------------
// 员工 / 任职 / 交接
// ---------------------------------------------------------------------------

pub async fn create_employee(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateEmployee,
) -> AppResult<Uuid> {
    require_len("staff_no", &input.staff_no, 1, 40)?;
    require_len("name", &input.name, 1, 100)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_employee WHERE staff_no = $1)")
            .bind(input.staff_no.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("09_005_STAFF_NO", "工号冲突"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO org_employee
            (staff_no, name, phone, email, hired_on, state, accepts_lead, on_duty, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, 'pending', $6, $7, $8, $8)
        RETURNING id
        "#,
    )
    .bind(input.staff_no.trim())
    .bind(input.name.trim())
    .bind(&input.phone)
    .bind(&input.email)
    .bind(input.hired_on)
    .bind(input.accepts_lead.unwrap_or(false))
    .bind(input.on_duty.unwrap_or(false))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_employee.create",
        "org_employee",
        Some(id),
        None,
        Some(json!({
            "staff_no": input.staff_no.trim(),
            "name": input.name.trim(),
            "hired_on": input.hired_on,
            "state": "pending",
            "has_phone": input.phone.is_some(),
            "has_email": input.email.is_some()
        })),
    )
    .await?;
    Ok(id)
}

pub async fn update_employee(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdateEmployee,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (String, bool, bool, i64)>(
        "SELECT name, accepts_lead, on_duty, row_version FROM org_employee WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.3)?;
    let new_name = match &input.name {
        Some(name) => {
            require_len("name", name, 1, 100)?;
            name.trim().to_string()
        }
        None => row.0.clone(),
    };
    let new_lead = input.accepts_lead.unwrap_or(row.1);
    let new_duty = input.on_duty.unwrap_or(row.2);
    let new_version = row.3 + 1;
    sqlx::query(
        r#"
        UPDATE org_employee
        SET name = $2, accepts_lead = $3, on_duty = $4,
            phone = COALESCE($5, phone), email = COALESCE($6, email),
            updated_at = $7, row_version = $8
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(&new_name)
    .bind(new_lead)
    .bind(new_duty)
    .bind(&input.phone)
    .bind(&input.email)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_employee.update",
        "org_employee",
        Some(id),
        Some(json!({"name": row.0, "accepts_lead": row.1, "on_duty": row.2})),
        Some(json!({"name": new_name, "accepts_lead": new_lead, "on_duty": new_duty})),
    )
    .await?;
    Ok((id, new_version))
}

pub async fn create_assignment(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    employee_id: Uuid,
    input: &CreateAssignment,
) -> AppResult<Uuid> {
    let emp_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
            .bind(employee_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    match emp_state.as_deref() {
        Some("departed") => {
            return Err(ApiError::state_conflict(
                "09_006_STATE",
                "离职员工不可登记任职",
            ));
        }
        Some(_) => {}
        None => return Err(ApiError::not_found()),
    }
    let dept_state: Option<String> = sqlx::query_scalar("SELECT state FROM org_dept WHERE id = $1")
        .bind(input.dept_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if dept_state.as_deref() != Some("active") {
        return Err(ApiError::invalid_field("dept_id", "部门不存在或未启用"));
    }
    let pos_active: Option<bool> =
        sqlx::query_scalar("SELECT active FROM org_position WHERE id = $1")
            .bind(input.position_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if pos_active != Some(true) {
        return Err(ApiError::invalid_field("position_id", "岗位不存在或已停用"));
    }
    if let Some(ends) = input.ends_at
        && ends <= input.starts_at
    {
        return Err(ApiError::invalid_field(
            "ends_at",
            "截止时间必须晚于开始时间",
        ));
    }
    if let Some(manager_id) = input.manager_id {
        if manager_id == employee_id {
            return Err(ApiError::guard("09_006_CYCLE", "直属上级不能是本人"));
        }
        let manager_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state IN ('active', 'leave'))",
        )
        .bind(manager_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !manager_ok {
            return Err(ApiError::invalid_field("manager_id", "直属上级无效"));
        }
        let cycle: bool = sqlx::query_scalar(
            r#"
            WITH RECURSIVE up AS (
                SELECT manager_id FROM org_assignment
                WHERE employee_id = $1 AND manager_id IS NOT NULL
                  AND (ends_at IS NULL OR ends_at > $3)
                UNION
                SELECT a.manager_id FROM org_assignment a JOIN up u ON a.employee_id = u.manager_id
                WHERE a.manager_id IS NOT NULL AND (a.ends_at IS NULL OR a.ends_at > $3)
            )
            SELECT EXISTS (SELECT 1 FROM up WHERE manager_id = $2)
            "#,
        )
        .bind(manager_id)
        .bind(employee_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if cycle {
            return Err(ApiError::guard("09_006_CYCLE", "主汇报线禁止成环"));
        }
    }
    if input.primary_job {
        let overlap: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM org_assignment
                WHERE employee_id = $1 AND primary_job
                  AND starts_at < COALESCE($3::timestamptz, 'infinity'::timestamptz)
                  AND COALESCE(ends_at, 'infinity'::timestamptz) > $2
            )
            "#,
        )
        .bind(employee_id)
        .bind(input.starts_at)
        .bind(input.ends_at)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if overlap {
            return Err(ApiError::guard("09_006_PRIMARY_OVERLAP", "主岗有效期重叠"));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO org_assignment
            (employee_id, dept_id, position_id, manager_id, primary_job, starts_at, ends_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
        RETURNING id
        "#,
    )
    .bind(employee_id)
    .bind(input.dept_id)
    .bind(input.position_id)
    .bind(input.manager_id)
    .bind(input.primary_job)
    .bind(input.starts_at)
    .bind(input.ends_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "org_employee.assignment",
        "org_assignment",
        Some(id),
        None,
        Some(json!({
            "employee_id": employee_id,
            "dept_id": input.dept_id,
            "position_id": input.position_id,
            "manager_id": input.manager_id,
            "primary_job": input.primary_job,
            "starts_at": input.starts_at,
            "ends_at": input.ends_at
        })),
    )
    .await?;
    Ok(id)
}

pub async fn transition_employee(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, row_version FROM org_employee WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;

    // 离职动作族 A04：在职直接离职，休假走 A05
    let effective_code = if action_code.eq_ignore_ascii_case("SM0905-1-A04") && row.0 == "leave" {
        "SM0905-1-A05"
    } else {
        action_code
    };
    let transition = find_transition(&SM0905_1, &row.0, effective_code)
        .ok_or_else(|| ApiError::state_conflict("09_042_STATE", "当前状态无适用状态转换"))?;
    match transition.code {
        "SM0905-1-A01" | "SM0905-1-A03" => {
            let has_primary: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS (
                    SELECT 1 FROM org_assignment
                    WHERE employee_id = $1 AND primary_job
                      AND starts_at <= $2 AND (ends_at IS NULL OR ends_at > $2)
                )
                "#,
            )
            .bind(id)
            .bind(ctx.now)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !has_primary {
                return Err(ApiError::guard("09_042_GUARD", "员工缺少有效主岗任职"));
            }
            if transition.code == "SM0905-1-A01" {
                let hired_on: chrono::NaiveDate =
                    sqlx::query_scalar("SELECT hired_on FROM org_employee WHERE id = $1")
                        .bind(id)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                if hired_on > today_beijing(ctx.now) {
                    return Err(ApiError::guard("09_042_GUARD", "入职日未到"));
                }
            }
        }
        "SM0905-1-A02" => {
            let handover: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM org_handover WHERE employee_id = $1 AND state = 'processing')",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !handover {
                return Err(ApiError::guard("09_043_GUARD", "休假前需有办理中的交接单"));
            }
        }
        "SM0905-1-A04" | "SM0905-1-A05" => {
            let account_state: Option<String> = sqlx::query_scalar(
                "SELECT state FROM iam_account WHERE employee_id = $1 AND realm = 'staff'",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if let Some(state) = account_state
                && state != "disabled"
            {
                return Err(ApiError::guard("09_045_GUARD", "离职前需先停用登录账号"));
            }
        }
        _ => {}
    }
    let new_version = row.1 + 1;
    sqlx::query(
        r#"
        UPDATE org_employee
        SET state = $2,
            resigned_on = CASE WHEN $2 = 'departed' THEN COALESCE(resigned_on, $3) ELSE resigned_on END,
            updated_at = $4, row_version = $5
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(transition.to)
    .bind(today_beijing(ctx.now))
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "org_employee.transition",
        "org_employee",
        Some(id),
        Some(json!({"state": row.0})),
        Some(json!({"state": transition.to, "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id,
        state: json!(transition.to),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

pub async fn create_handover(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateHandover,
) -> AppResult<Uuid> {
    if !matches!(input.kind.as_str(), "transfer" | "leave" | "vacation") {
        return Err(ApiError::invalid_field(
            "kind",
            "交接类型仅允许 transfer/leave/vacation",
        ));
    }
    let emp_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
            .bind(input.employee_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !matches!(emp_state.as_deref(), Some("active") | Some("leave")) {
        return Err(ApiError::invalid_field("employee_id", "移交人无效"));
    }
    let owner_id = input.owner_id.unwrap_or(input.employee_id);
    let owner_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(owner_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !owner_ok {
        return Err(ApiError::invalid_field("owner_id", "办理人无效"));
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO org_handover (employee_id, kind, starts_at, owner_id, state, created_at, updated_at)
        VALUES ($1, $2, $3, $4, 'draft', $5, $5)
        RETURNING id
        "#,
    )
    .bind(input.employee_id)
    .bind(&input.kind)
    .bind(input.starts_at)
    .bind(owner_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for item in &input.items {
        require_len("resource", &item.resource, 1, 48)?;
        sqlx::query(
            r#"
            INSERT INTO org_handover_item (handover_id, resource, object_id, receiver_id, state, created_at, updated_at)
            VALUES ($1, $2, $3, $4, 'pending', $5, $5)
            "#,
        )
        .bind(id)
        .bind(item.resource.trim())
        .bind(item.object_id)
        .bind(item.receiver_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    write_audit(
        tx,
        ctx,
        "org_handover.create",
        "org_handover",
        Some(id),
        None,
        Some(json!({
            "employee_id": input.employee_id,
            "kind": input.kind,
            "owner_id": owner_id,
            "items": input.items.len(),
            "state": "draft"
        })),
    )
    .await?;
    Ok(id)
}

pub async fn transition_handover(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, row_version FROM org_handover WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let transition = find_transition(&SM0907_1, &row.0, action_code)
        .ok_or_else(|| ApiError::state_conflict("09_046_STATE", "当前状态无适用状态转换"))?;
    if transition.code == "SM0907-1-A02" {
        let unfinished: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM org_handover_item WHERE handover_id = $1 AND state <> 'accepted'",
        )
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if unfinished > 0 {
            return Err(ApiError::guard("09_047_GUARD", "仍有未完成交接项"));
        }
    }
    let new_version = row.1 + 1;
    sqlx::query(
        "UPDATE org_handover SET state = $2, finished_at = CASE WHEN $2 = 'done' THEN $3 ELSE finished_at END, updated_at = $3, row_version = $4 WHERE id = $1",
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
        "org_handover.transition",
        "org_handover",
        Some(id),
        Some(json!({"state": row.0})),
        Some(json!({"state": transition.to, "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id,
        state: json!(transition.to),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

pub async fn transition_handover_item(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    input: Option<&ReassignItem>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (String, Option<Uuid>, i64)>(
        "SELECT state, receiver_id, row_version FROM org_handover_item WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    let transition = find_transition(&SM0908_1, &row.0, action_code)
        .ok_or_else(|| ApiError::state_conflict("09_048_STATE", "当前状态无适用状态转换"))?;
    let new_receiver = match transition.code {
        "SM0908-1-A01" => {
            let Some(receiver) = row.1 else {
                return Err(ApiError::guard("09_048_GUARD", "未指定接收人"));
            };
            let ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state IN ('active', 'leave'))",
            )
            .bind(receiver)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::guard("09_048_GUARD", "接收人不具备资格"));
            }
            Some(receiver)
        }
        "SM0908-1-A03" => {
            let receiver = input
                .map(|i| i.receiver_id)
                .ok_or_else(|| ApiError::invalid_field("receiver_id", "重派必须指定接收人"))?;
            let ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
            )
            .bind(receiver)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::invalid_field("receiver_id", "接收人无效"));
            }
            Some(receiver)
        }
        _ => row.1,
    };
    let new_version = row.2 + 1;
    sqlx::query(
        r#"
        UPDATE org_handover_item
        SET state = $2, receiver_id = $3,
            accepted_at = CASE WHEN $2 = 'accepted' THEN $4 ELSE accepted_at END,
            updated_at = $4, row_version = $5
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(transition.to)
    .bind(new_receiver)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_audit(
        tx,
        ctx,
        "org_handover_item.transition",
        "org_handover_item",
        Some(id),
        Some(json!({"state": row.0, "receiver_id": row.1})),
        Some(json!({"state": transition.to, "receiver_id": new_receiver, "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id,
        state: json!(transition.to),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

// ---------------------------------------------------------------------------
// 登录账号与密码
// ---------------------------------------------------------------------------

pub async fn create_account(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    employee_id: Uuid,
    input: &CreateAccount,
) -> AppResult<(Uuid, DateTime<Utc>)> {
    require_len("login", &input.login, 1, 150)?;
    let emp_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM org_employee WHERE id = $1")
            .bind(employee_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if emp_state.as_deref() == Some("departed") || emp_state.is_none() {
        return Err(ApiError::invalid_field("employee_id", "员工不存在或已离职"));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM iam_account WHERE realm = 'staff' AND login = $1)",
    )
    .bind(input.login.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("09_007_LOGIN", "登录名已存在"));
    }
    let has_account: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM iam_account WHERE realm = 'staff' AND employee_id = $1)",
    )
    .bind(employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if has_account {
        return Err(ApiError::conflict("09_007_ACCOUNT", "该员工已有后台账号"));
    }
    let account_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_account (realm, login, employee_id, state, mfa_required, created_at, updated_at)
        VALUES ('staff', $1, $2, 'pending', $3, $4, $4)
        RETURNING id
        "#,
    )
    .bind(input.login.trim())
    .bind(employee_id)
    .bind(input.mfa_required)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (_, digest) = issue_challenge_token();
    let expires_at = ctx.now + Duration::hours(24);
    sqlx::query(
        r#"
        INSERT INTO iam_challenge (account_id, purpose, digest, expires_at, created_at, updated_at)
        VALUES ($1, 'activate', $2, $3, $4, $4)
        "#,
    )
    .bind(account_id)
    .bind(&digest)
    .bind(expires_at)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_policy_event(
        tx,
        ctx,
        "account",
        account_id,
        None,
        json!({"state": "pending", "login": input.login.trim(), "employee_id": employee_id}),
        "开通后台账号",
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "iam_account.create",
        "iam_account",
        Some(account_id),
        None,
        Some(json!({
            "login": input.login.trim(),
            "employee_id": employee_id,
            "state": "pending",
            "mfa_required": input.mfa_required
        })),
    )
    .await?;
    Ok((account_id, expires_at))
}

/// 发起密码重置：返回挑战编号与到期时间；原始一次性凭据由受控通知通道投递，不入日志。
pub async fn issue_reset_challenge(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    account_id: Uuid,
) -> AppResult<(Uuid, DateTime<Utc>)> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM iam_account WHERE id = $1")
        .bind(account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let Some(state) = state else {
        return Err(ApiError::not_found());
    };
    if state == "disabled" {
        return Err(ApiError::state_conflict("09_011_STATE", "停用账号不可重置"));
    }
    let (_, digest) = issue_challenge_token();
    let expires_at = ctx.now + Duration::hours(1);
    let challenge_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_challenge (account_id, purpose, digest, expires_at, created_at, updated_at)
        VALUES ($1, 'reset', $2, $3, $4, $4)
        RETURNING id
        "#,
    )
    .bind(account_id)
    .bind(&digest)
    .bind(expires_at)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "iam_account.reset",
        "iam_account",
        Some(account_id),
        None,
        Some(json!({"challenge_id": challenge_id, "expires_at": expires_at})),
    )
    .await?;
    Ok((challenge_id, expires_at))
}

pub async fn complete_password(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CompletePassword,
) -> AppResult<Value> {
    let challenge = sqlx::query_as::<_, (Uuid, String, String, DateTime<Utc>, Option<DateTime<Utc>>, i32)>(
        "SELECT account_id, purpose, digest, expires_at, used_at, attempts FROM iam_challenge WHERE id = $1 FOR UPDATE",
    )
    .bind(input.challenge_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| ApiError::invalid_field("challenge_id", "验证请求不存在"))?;
    if challenge.4.is_some() {
        return Err(ApiError::state_conflict("09_012_STATE", "一次性凭据已使用"));
    }
    if challenge.3 <= ctx.now || challenge.5 >= 5 {
        return Err(ApiError::state_conflict("09_012_STATE", "一次性凭据已失效"));
    }
    let provided = hash_token(&input.token);
    if !constant_time_eq(provided.as_bytes(), challenge.2.as_bytes()) {
        sqlx::query(
            "UPDATE iam_challenge SET attempts = attempts + 1, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(input.challenge_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        return Err(ApiError::invalid_field("token", "凭据不正确"));
    }
    let account = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, auth_epoch FROM iam_account WHERE id = $1 FOR UPDATE",
    )
    .bind(challenge.0)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if account.0 == "disabled" {
        return Err(ApiError::state_conflict("09_012_STATE", "停用账号不可激活"));
    }
    let pwd_hash = hash_password(&input.new_password)?;
    let new_state = match account.0.as_str() {
        "pending" | "locked" => "active",
        other => other,
    };
    sqlx::query(
        r#"
        UPDATE iam_account
        SET pwd_hash = $2, state = $3, failed = 0, locked_until = NULL,
            auth_epoch = auth_epoch + 1, updated_at = $4, row_version = row_version + 1
        WHERE id = $1
        "#,
    )
    .bind(challenge.0)
    .bind(&pwd_hash)
    .bind(new_state)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE account_id = $1 AND revoked_at IS NULL",
    )
    .bind(challenge.0)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_challenge SET used_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(input.challenge_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_policy_event(
        tx,
        ctx,
        "account",
        challenge.0,
        Some(json!({"state": account.0})),
        json!({"state": new_state, "purpose": challenge.1, "sessions_revoked": true}),
        "激活或重设密码",
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "auth.password.complete",
        "iam_account",
        Some(challenge.0),
        Some(json!({"state": account.0, "epoch": account.1})),
        Some(
            json!({"state": new_state, "epoch": account.1 + 1, "challenge_id": input.challenge_id}),
        ),
    )
    .await?;
    Ok(json!({
        "account_id": challenge.0,
        "state": new_state,
        "sessions_revoked": true
    }))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub async fn disable_account(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    account_id: Uuid,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (String, i64)>(
        "SELECT state, row_version FROM iam_account WHERE id = $1 FOR UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.1)?;
    let action_code = match row.0.as_str() {
        "pending" => "SM0909-1-A04",
        "active" => "SM0909-1-A05",
        "locked" => "SM0909-1-A06",
        _ => return Err(ApiError::state_conflict("09_027_STATE", "账号已停用")),
    };
    let transition = find_transition(&SM0909_1, &row.0, action_code)
        .ok_or_else(|| ApiError::state_conflict("09_027_STATE", "当前状态无适用状态转换"))?;
    // 禁止停用最后一名有效管理员
    let is_admin: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM iam_binding b JOIN iam_role r ON r.id = b.role_id
            WHERE b.account_id = $1 AND r.code = 'org_admin' AND r.active
              AND b.revoked_at IS NULL AND b.starts_at <= $2
              AND (b.ends_at IS NULL OR b.ends_at > $2)
        )
        "#,
    )
    .bind(account_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if is_admin {
        let others: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(DISTINCT b.account_id)
            FROM iam_binding b
            JOIN iam_role r ON r.id = b.role_id
            JOIN iam_account a ON a.id = b.account_id
            WHERE r.code = 'org_admin' AND r.active AND a.state = 'active'
              AND b.revoked_at IS NULL AND b.starts_at <= $2
              AND (b.ends_at IS NULL OR b.ends_at > $2)
              AND b.account_id <> $1
            "#,
        )
        .bind(account_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if others == 0 {
            return Err(ApiError::guard(
                "09_027_GUARD",
                "禁止停用最后一名有效管理员",
            ));
        }
    }
    let new_version = row.1 + 1;
    sqlx::query(
        r#"
        UPDATE iam_account
        SET state = 'disabled', disabled_at = $2, auth_epoch = auth_epoch + 1,
            updated_at = $2, row_version = $3
        WHERE id = $1
        "#,
    )
    .bind(account_id)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE account_id = $1 AND revoked_at IS NULL",
    )
    .bind(account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let history_id = write_policy_event(
        tx,
        ctx,
        "account",
        account_id,
        Some(json!({"state": row.0})),
        json!({"state": "disabled", "action_code": transition.code, "sessions_revoked": true}),
        reason,
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "iam_account.disable",
        "iam_account",
        Some(account_id),
        Some(json!({"state": row.0})),
        Some(json!({"state": "disabled", "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id: account_id,
        state: json!("disabled"),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

// ---------------------------------------------------------------------------
// 角色 / 绑定 / 授权规则
// ---------------------------------------------------------------------------

pub async fn create_role(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateRole,
) -> AppResult<Uuid> {
    if !matches!(input.realm.as_str(), "staff" | "customer") {
        return Err(ApiError::invalid_field(
            "realm",
            "realm 仅允许 staff 或 customer",
        ));
    }
    require_len("code", &input.code, 1, 48)?;
    require_len("name", &input.name, 1, 100)?;
    let owner_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM iam_account WHERE id = $1 AND state <> 'disabled')",
    )
    .bind(input.owner_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !owner_ok {
        return Err(ApiError::invalid_field("owner_id", "角色负责人无效"));
    }
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_role WHERE realm = $1 AND code = $2)")
            .bind(&input.realm)
            .bind(input.code.trim())
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if exists {
        return Err(ApiError::conflict("09_019_ROLE_CODE", "角色编码冲突"));
    }
    let scope = serde_json::to_value(&input.scope).map_err(ApiError::internal)?;
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_role (realm, code, name, owner_id, scope, builtin, active, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, false, true, $6, $6)
        RETURNING id
        "#,
    )
    .bind(&input.realm)
    .bind(input.code.trim())
    .bind(input.name.trim())
    .bind(input.owner_id)
    .bind(&scope)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_policy_event(
        tx,
        ctx,
        "role",
        id,
        None,
        json!({"realm": input.realm, "code": input.code.trim(), "name": input.name.trim(), "scope": scope}),
        "建立角色",
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "iam_role.create",
        "iam_role",
        Some(id),
        None,
        Some(json!({
            "realm": input.realm,
            "code": input.code.trim(),
            "name": input.name.trim(),
            "scope": scope,
            "active": true
        })),
    )
    .await?;
    Ok(id)
}

pub async fn update_role(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    input: &UpdateRole,
) -> AppResult<(Uuid, i64)> {
    let row = sqlx::query_as::<_, (String, Value, i64)>(
        "SELECT name, scope, row_version FROM iam_role WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    let new_name = match &input.name {
        Some(name) => {
            require_len("name", name, 1, 100)?;
            name.trim().to_string()
        }
        None => row.0.clone(),
    };
    let new_scope = match &input.scope {
        Some(scope) => serde_json::to_value(scope).map_err(ApiError::internal)?,
        None => row.1.clone(),
    };
    let new_version = row.2 + 1;
    sqlx::query(
        "UPDATE iam_role SET name = $2, scope = $3, updated_at = $4, row_version = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(&new_name)
    .bind(&new_scope)
    .bind(ctx.now)
    .bind(new_version)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_audit(
        tx,
        ctx,
        "iam_role.update",
        "iam_role",
        Some(id),
        Some(json!({"name": row.0, "scope": row.1})),
        Some(json!({"name": new_name, "scope": new_scope})),
    )
    .await?;
    Ok((id, new_version))
}

pub async fn transition_role(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action_code: &str,
    if_match: Option<&str>,
    reason: &str,
) -> AppResult<TransitionOutcome> {
    require_reason(reason)?;
    let row = sqlx::query_as::<_, (bool, String, i64)>(
        "SELECT active, code, row_version FROM iam_role WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    check_if_match(true, if_match, row.2)?;
    let current = if row.0 { "true" } else { "false" };
    let transition = find_transition(&SM0916_1, current, action_code)
        .ok_or_else(|| ApiError::state_conflict("09_053_STATE", "当前状态无适用状态转换"))?;
    if transition.to == "false" && row.1 == "org_admin" {
        let other_admins: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(DISTINCT b.account_id)
            FROM iam_binding b JOIN iam_role r ON r.id = b.role_id JOIN iam_account a ON a.id = b.account_id
            WHERE r.code = 'org_admin' AND r.active AND a.state = 'active'
              AND b.revoked_at IS NULL AND b.starts_at <= $2
              AND (b.ends_at IS NULL OR b.ends_at > $2)
              AND r.id <> $1
            "#,
        )
        .bind(id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if other_admins == 0 {
            return Err(ApiError::guard("09_053_GUARD", "不影响最后管理员"));
        }
    }
    let new_active = transition.to == "true";
    let new_version = row.2 + 1;
    sqlx::query("UPDATE iam_role SET active = $2, updated_at = $3, row_version = $4 WHERE id = $1")
        .bind(id)
        .bind(new_active)
        .bind(ctx.now)
        .bind(new_version)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let history_id = write_policy_event(
        tx,
        ctx,
        "role",
        id,
        Some(json!({"active": row.0})),
        json!({"active": new_active, "action_code": transition.code}),
        reason,
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "iam_role.transition",
        "iam_role",
        Some(id),
        Some(json!({"active": row.0})),
        Some(json!({"active": new_active, "action_code": transition.code})),
    )
    .await?;
    Ok(TransitionOutcome {
        id,
        state: json!(new_active),
        row_version: new_version,
        action_code: transition.code.to_string(),
        history_id,
    })
}

pub async fn create_binding(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    account_id: Uuid,
    if_match: Option<&str>,
    input: &CreateBinding,
) -> AppResult<Uuid> {
    let acc = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT realm, state, row_version FROM iam_account WHERE id = $1 FOR UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)?;
    if acc.1 == "disabled" {
        return Err(ApiError::state_conflict("09_020_STATE", "账号已停用"));
    }
    check_if_match(true, if_match, acc.2)?;
    let role =
        sqlx::query_as::<_, (String, bool)>("SELECT realm, active FROM iam_role WHERE id = $1")
            .bind(input.role_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(|| ApiError::invalid_field("role_id", "角色不存在"))?;
    if !role.1 || role.0 != acc.0 {
        return Err(ApiError::invalid_field(
            "role_id",
            "角色不可用或身份域不匹配",
        ));
    }
    if let Some(ends) = input.ends_at
        && ends <= input.starts_at
    {
        return Err(ApiError::invalid_field(
            "ends_at",
            "截止时间必须晚于开始时间",
        ));
    }
    if let Some(assignment_id) = input.assignment_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM org_assignment a JOIN iam_account acc ON acc.employee_id = a.employee_id WHERE a.id = $1 AND acc.id = $2)",
        )
        .bind(assignment_id)
        .bind(account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field("assignment_id", "任职不属于该账号"));
        }
    }
    if let Some(member_id) = input.member_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM iam_member WHERE id = $1 AND account_id = $2)",
        )
        .bind(member_id)
        .bind(account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field("member_id", "客户成员不属于该账号"));
        }
    }
    let binding_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_binding
            (account_id, role_id, assignment_id, member_id, starts_at, ends_at, granted_by, approval_id, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)
        RETURNING id
        "#,
    )
    .bind(account_id)
    .bind(input.role_id)
    .bind(input.assignment_id)
    .bind(input.member_id)
    .bind(input.starts_at)
    .bind(input.ends_at)
    .bind(ctx.principal.account_id)
    .bind(input.approval_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_policy_event(
        tx,
        ctx,
        "account",
        account_id,
        None,
        json!({
            "binding_id": binding_id,
            "role_id": input.role_id,
            "assignment_id": input.assignment_id,
            "member_id": input.member_id,
            "starts_at": input.starts_at,
            "ends_at": input.ends_at
        }),
        "授予角色",
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "iam_account.binding",
        "iam_binding",
        Some(binding_id),
        None,
        Some(json!({
            "account_id": account_id,
            "role_id": input.role_id,
            "starts_at": input.starts_at,
            "ends_at": input.ends_at
        })),
    )
    .await?;
    Ok(binding_id)
}

pub async fn create_rule(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: &CreateRule,
) -> AppResult<Uuid> {
    if !matches!(input.subject_kind.as_str(), "role" | "account" | "member") {
        return Err(ApiError::invalid_field(
            "subject_kind",
            "subject_kind 仅允许 role/account/member",
        ));
    }
    if !matches!(input.effect.as_str(), "allow" | "deny") {
        return Err(ApiError::invalid_field(
            "effect",
            "effect 仅允许 allow 或 deny",
        ));
    }
    let Some(scope_kind) = ScopeKind::parse(&input.scope_kind) else {
        return Err(ApiError::invalid_field("scope_kind", "未知数据范围"));
    };
    require_len("resource", &input.resource, 1, 60)?;
    require_len("action", &input.action, 1, 48)?;
    if let Some(ends) = input.ends_at
        && ends <= input.starts_at
    {
        return Err(ApiError::invalid_field(
            "ends_at",
            "截止时间必须晚于开始时间",
        ));
    }
    let (role_id, account_id, member_id) = match input.subject_kind.as_str() {
        "role" => {
            let ok: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_role WHERE id = $1)")
                    .bind(input.subject_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::invalid_field("subject_id", "角色不存在"));
            }
            (Some(input.subject_id), None, None)
        }
        "account" => {
            let ok: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_account WHERE id = $1)")
                    .bind(input.subject_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::invalid_field("subject_id", "账号不存在"));
            }
            (None, Some(input.subject_id), None)
        }
        _ => {
            let ok: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM iam_member WHERE id = $1)")
                    .bind(input.subject_id)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::invalid_field("subject_id", "客户成员不存在"));
            }
            (None, None, Some(input.subject_id))
        }
    };
    let scope_spec = serde_json::to_value(&input.scope_spec).map_err(ApiError::internal)?;
    let field_modes = serde_json::to_value(&input.field_modes).map_err(ApiError::internal)?;
    let rule_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO iam_rule
            (role_id, account_id, member_id, resource, action, effect, scope_kind, scope_spec,
             field_modes, starts_at, ends_at, approval_id, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $13)
        RETURNING id
        "#,
    )
    .bind(role_id)
    .bind(account_id)
    .bind(member_id)
    .bind(input.resource.trim())
    .bind(input.action.trim())
    .bind(&input.effect)
    .bind(scope_kind.as_str())
    .bind(&scope_spec)
    .bind(&field_modes)
    .bind(input.starts_at)
    .bind(input.ends_at)
    .bind(input.approval_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_policy_event(
        tx,
        ctx,
        "rule",
        rule_id,
        None,
        json!({
            "subject_kind": input.subject_kind,
            "subject_id": input.subject_id,
            "resource": input.resource.trim(),
            "action": input.action.trim(),
            "effect": input.effect,
            "scope_kind": scope_kind.as_str(),
            "scope_spec": scope_spec
        }),
        "增设授权规则",
    )
    .await?;
    write_audit(
        tx,
        ctx,
        "iam_rule.create",
        "iam_rule",
        Some(rule_id),
        None,
        Some(json!({
            "subject_kind": input.subject_kind,
            "subject_id": input.subject_id,
            "resource": input.resource.trim(),
            "action": input.action.trim(),
            "effect": input.effect,
            "scope_kind": scope_kind.as_str()
        })),
    )
    .await?;
    Ok(rule_id)
}

/// 计算有效规则（供测试与内部复用）。
pub async fn rules_for(
    pool: &PgPool,
    account_id: Uuid,
    member_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> AppResult<Vec<hope_core::EffectiveRule>> {
    crate::auth::load_rules(pool, account_id, member_id, now).await
}

/// 供测试校验：密码摘要不含明文。
pub fn hash_for_test(password: &str) -> AppResult<String> {
    hash_password(password)
}

pub fn digest_for_test(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}
