use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::models::*;
use crate::service::{
    NotifyAccount, TransitionLog, account_for_employee, actor_emp, check_version,
    ensure_supervisor, notify_account, reason_field, text_field, ticket_row, write_transition,
};
use crate::sla::{
    self, ClockSnapshot, compute_warn_due, excluded_seconds, reanchor_clock, settled_spent_seconds,
};
use crate::state;

pub async fn create_group(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    b: CreateGroup,
) -> AppResult<Value> {
    let code = text_field("code", &b.code, 1, 40)?;
    let name = text_field("name", &b.name, 1, 100)?;
    let dept_ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM org_dept WHERE id = $1)")
        .bind(b.dept_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let lead_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(b.lead_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let cal_ok: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_calendar WHERE id = $1)")
            .bind(b.calendar_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if !dept_ok || !lead_ok || !cal_ok {
        return Err(ApiError::new(
            422,
            "05_018_REFERENCE",
            "部门/主管/日历引用无效",
        ));
    }
    let dup: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM svc_group WHERE code = $1)")
        .bind(&code)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::new(409, "05_018_DUPLICATE", "服务组编码重复"));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_group (id, code, name, dept_id, lead_id, calendar_id) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(&code)
    .bind(&name)
    .bind(b.dept_id)
    .bind(b.lead_id)
    .bind(b.calendar_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_group.create",
        "svc_group",
        Some(id),
        None,
        Some(json!({"code": code, "name": name, "dept_id": b.dept_id, "lead_id": b.lead_id, "calendar_id": b.calendar_id})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

pub async fn create_category(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    b: CreateCategory,
) -> AppResult<Value> {
    let code = text_field("code", &b.code, 1, 40)?;
    let name = text_field("name", &b.name, 1, 100)?;
    let template = validate_template(&b.template)?;
    if let Some(gid) = b.group_id {
        let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM svc_group WHERE id = $1)")
            .bind(gid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::new(422, "05_019_REFERENCE", "默认组不存在"));
        }
    }
    let dup: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM svc_category WHERE code = $1)")
            .bind(&code)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::new(409, "05_019_DUPLICATE", "工单分类编码重复"));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_category (id, code, name, group_id, template, complaint) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(&code)
    .bind(&name)
    .bind(b.group_id)
    .bind(&template)
    .bind(b.complaint.unwrap_or(false))
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_category.create",
        "svc_category",
        Some(id),
        None,
        Some(json!({"code": code, "name": name, "group_id": b.group_id, "complaint": b.complaint.unwrap_or(false)})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

fn validate_template(v: &Value) -> AppResult<Value> {
    let obj = v
        .as_object()
        .ok_or_else(|| ApiError::invalid_field("template", "模板须为对象"))?;
    let fields = obj.get("fields").and_then(|x| x.as_array());
    let required = obj.get("required").and_then(|x| x.as_array());
    let (Some(fields), Some(required)) = (fields, required) else {
        return Err(ApiError::invalid_field(
            "template",
            "模板须包含 fields 与 required 字符串数组",
        ));
    };
    if !fields.iter().all(|x| x.is_string()) || !required.iter().all(|x| x.is_string()) {
        return Err(ApiError::invalid_field(
            "template",
            "fields/required 须为字符串数组",
        ));
    }
    if fields.len() > 100 || required.len() > 100 {
        return Err(ApiError::invalid_field("template", "模板字段过多"));
    }
    for req in required {
        if !fields.iter().any(|f| f == req) {
            return Err(ApiError::invalid_field(
                "template",
                "必填字段不在 fields 中",
            ));
        }
    }
    Ok(json!({"fields": fields, "required": required}))
}

pub async fn create_shift(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    b: CreateShift,
) -> AppResult<Value> {
    if b.ends_at <= b.starts_at {
        return Err(ApiError::invalid_field("ends_at", "结束时间须晚于开始时间"));
    }
    if !(1..=999).contains(&b.capacity) {
        return Err(ApiError::invalid_field("capacity", "并行上限须在 1 至 999"));
    }
    let skills = validate_skills(&b.skills)?;
    let gid: Option<String> = sqlx::query_scalar("SELECT code FROM svc_group WHERE id = $1")
        .bind(b.group_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let emp_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(b.employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if gid.is_none() || !emp_ok {
        return Err(ApiError::new(
            422,
            "05_020_REFERENCE",
            "服务组或员工引用无效",
        ));
    }
    let dup: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM svc_shift WHERE group_id = $1 AND employee_id = $2 AND starts_at = $3)",
    )
    .bind(b.group_id)
    .bind(b.employee_id)
    .bind(b.starts_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::new(
            409,
            "05_020_DUPLICATE",
            "同组同员工同开始时间排班重复",
        ));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_shift (id, group_id, employee_id, starts_at, ends_at, skills, capacity, backup) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(b.group_id)
    .bind(b.employee_id)
    .bind(b.starts_at)
    .bind(b.ends_at)
    .bind(&skills)
    .bind(b.capacity)
    .bind(b.backup.unwrap_or(false))
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_shift.create",
        "svc_shift",
        Some(id),
        None,
        Some(json!({"group_id": b.group_id, "employee_id": b.employee_id, "capacity": b.capacity})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

fn validate_skills(v: &Value) -> AppResult<Value> {
    let obj = v
        .as_object()
        .ok_or_else(|| ApiError::invalid_field("skills", "技能须为对象"))?;
    let skills = obj
        .get("skills")
        .and_then(|x| x.as_array())
        .ok_or_else(|| ApiError::invalid_field("skills.skills", "skills 须为字符串数组"))?;
    if !skills.iter().all(|x| x.is_string()) || skills.len() > 100 {
        return Err(ApiError::invalid_field(
            "skills.skills",
            "skills 须为字符串数组",
        ));
    }
    let products = obj
        .get("product_ids")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut pids = Vec::new();
    for p in &products {
        let s = p
            .as_str()
            .ok_or_else(|| ApiError::invalid_field("skills.product_ids", "产品编号须为 UUID"))?;
        let id = Uuid::parse_str(s)
            .map_err(|_| ApiError::invalid_field("skills.product_ids", "产品编号须为 UUID"))?;
        pids.push(id);
    }
    let mut arr: Vec<Value> = skills.clone();
    arr.extend(pids.iter().map(|id| Value::String(id.to_string())));
    Ok(json!({"skills": skills, "product_ids": pids, "items": arr}))
}

pub async fn create_incident(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    b: CreateIncident,
) -> AppResult<Value> {
    let code = text_field("code", &b.code, 1, 48)?;
    let title = text_field("title", &b.title, 1, 200)?;
    let lead_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(b.lead_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !lead_ok {
        return Err(ApiError::new(422, "05_021_REFERENCE", "协调人无效"));
    }
    let dup: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM svc_incident WHERE code = $1)")
            .bind(&code)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if dup {
        return Err(ApiError::new(409, "05_021_DUPLICATE", "事件号重复"));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_incident (id, code, title, lead_id, started_at, status) VALUES ($1,$2,$3,$4,$5,'open')",
    )
    .bind(id)
    .bind(&code)
    .bind(&title)
    .bind(b.lead_id)
    .bind(b.started_at)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_incident.create",
        "svc_incident",
        Some(id),
        None,
        Some(json!({"code": code, "title": title, "lead_id": b.lead_id})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": 1}))
}

pub async fn patch_group(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    b: PatchGroup,
) -> AppResult<Value> {
    let row: Option<(Option<String>, Option<Uuid>, i64)> =
        sqlx::query_as("SELECT name, lead_id, row_version FROM svc_group WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((old_name, old_lead, rv)) = row else {
        return Err(ApiError::not_found());
    };
    check_version(if_match, rv, "05_022_LOCKED")?;
    if b.name.is_none() && b.lead_id.is_none() {
        return Err(ApiError::new(422, "05_022_EMPTY", "无变更字段"));
    }
    let name = match b.name {
        Some(v) => Some(text_field("name", &v, 1, 100)?),
        None => old_name.clone(),
    };
    let lead = match b.lead_id {
        Some(v) => {
            let ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
            )
            .bind(v)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !ok {
                return Err(ApiError::new(422, "05_022_EMPTY", "主管无效"));
            }
            Some(v)
        }
        None => old_lead,
    };
    sqlx::query(
        "UPDATE svc_group SET name = $2, lead_id = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(lead)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_group.update",
        "svc_group",
        Some(id),
        Some(json!({"name": old_name, "lead_id": old_lead})),
        Some(json!({"name": name, "lead_id": lead})),
    )
    .await?;
    Ok(json!({"id": id, "row_version": rv + 1}))
}

pub async fn transition_group(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    if_match: Option<&str>,
    b: ActionReq,
) -> AppResult<Value> {
    let _emp = actor_emp(ctx)?;
    let row: Option<(bool, i64)> =
        sqlx::query_as("SELECT active, row_version FROM svc_group WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((active, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let act = action.to_ascii_lowercase();
    let next = state::toggle_next(active, &act).ok_or_else(|| {
        ApiError::new(
            422,
            format!("05_{}_STATE", action_no(&act)),
            "当前状态不允许该动作",
        )
    })?;
    check_version(if_match, rv, "05_023_GUARD")?;
    let reason = reason_field(&b.reason, "05_023_GUARD")?;
    sqlx::query(
        "UPDATE svc_group SET active = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(id)
    .bind(next)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = hope_iam::write_audit(
        tx,
        ctx,
        "svc_group.transition",
        "svc_group",
        Some(id),
        Some(json!({"active": active})),
        Some(json!({"active": next, "action": act, "reason": reason})),
    )
    .await?;
    Ok(
        json!({"id": id, "active": next, "row_version": rv + 1, "action_code": act, "history_id": audit_id}),
    )
}

pub async fn transition_category(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    if_match: Option<&str>,
    b: ActionReq,
) -> AppResult<Value> {
    let _emp = actor_emp(ctx)?;
    let row: Option<(bool, i64)> =
        sqlx::query_as("SELECT active, row_version FROM svc_category WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((active, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let act = action.to_ascii_lowercase();
    let next = state::toggle_next(active, &act).ok_or_else(|| {
        ApiError::new(
            422,
            format!("05_{}_STATE", action_no(&act)),
            "当前状态不允许该动作",
        )
    })?;
    check_version(if_match, rv, "05_025_GUARD")?;
    let reason = reason_field(&b.reason, "05_025_GUARD")?;
    sqlx::query(
        "UPDATE svc_category SET active = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(id)
    .bind(next)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = hope_iam::write_audit(
        tx,
        ctx,
        "svc_category.transition",
        "svc_category",
        Some(id),
        Some(json!({"active": active})),
        Some(json!({"active": next, "action": act, "reason": reason})),
    )
    .await?;
    Ok(
        json!({"id": id, "active": next, "row_version": rv + 1, "action_code": act, "history_id": audit_id}),
    )
}

fn action_no(act: &str) -> &'static str {
    if act.contains("0504") {
        "027"
    } else if act.contains("0503") {
        "025"
    } else if act.contains("0501") {
        "023"
    } else {
        "030"
    }
}

pub async fn transition_incident(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    if_match: Option<&str>,
    b: ActionReq,
) -> AppResult<Value> {
    let _emp = actor_emp(ctx)?;
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT status, row_version FROM svc_incident WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((status, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let act = action.to_ascii_lowercase();
    let api_no = match act.as_str() {
        "sm0504-1-a01" => "027",
        "sm0504-1-a02" => "028",
        "sm0504-1-a03" => "029",
        _ => return Err(ApiError::new(422, "05_027_STATE", "未知动作")),
    };
    let next = state::incident_next(&status, &act)
        .ok_or_else(|| ApiError::new(422, format!("05_{api_no}_STATE"), "当前状态不允许该动作"))?;
    let code = format!("05_{api_no}_GUARD");
    let code = code.as_str();
    check_version(if_match, rv, code)?;
    let reason = reason_field(&b.reason, code)?;
    if act == "sm0504-1-a01" {
        sqlx::query(
            "UPDATE svc_incident SET status = $2, resolved_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(next)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    } else if act == "sm0504-1-a02" {
        sqlx::query(
            "UPDATE svc_incident SET status = $2, resolved_at = NULL, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(next)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    } else {
        sqlx::query(
            "UPDATE svc_incident SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(next)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    let audit_id = hope_iam::write_audit(
        tx,
        ctx,
        "svc_incident.transition",
        "svc_incident",
        Some(id),
        Some(json!({"status": status})),
        Some(json!({"status": next, "action": act, "reason": reason})),
    )
    .await?;
    Ok(
        json!({"id": id, "status": next, "row_version": rv + 1, "action_code": act, "history_id": audit_id}),
    )
}

/// 工单主档流转（API-05-030/031/032/033/034）。
pub async fn transition_ticket(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    if_match: Option<&str>,
    b: ActionReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    let t = ticket_row(tx, id).await?;
    let mut act = action.to_ascii_lowercase();
    if act == "sm0505-1-a11" || act == "cancel" {
        act = state::cancel_action_for(&t.status)
            .ok_or_else(|| ApiError::new(422, "05_034_STATE", "当前状态不可取消"))?
            .to_string();
    }
    if !matches!(
        act.as_str(),
        "sm0505-1-a01"
            | "sm0505-1-a02"
            | "sm0505-1-a03"
            | "sm0505-1-a10"
            | "sm0505-1-a11"
            | "sm0505-1-a12"
            | "sm0505-1-a13"
            | "sm0505-1-a14"
            | "sm0505-1-a15"
    ) {
        return Err(ApiError::new(422, "05_030_STATE", "不支持的动作码"));
    }
    let api_no = match act.as_str() {
        "sm0505-1-a01" => "030",
        "sm0505-1-a02" => "031",
        "sm0505-1-a03" => "032",
        "sm0505-1-a10" => "033",
        _ => "034",
    };
    let state_code = format!("05_{api_no}_STATE");
    let guard_code = format!("05_{api_no}_GUARD");
    let next = state::ticket_next(&t.status, &act)
        .ok_or_else(|| ApiError::new(422, state_code.clone(), "当前状态不允许该动作"))?;
    check_version(if_match, t.row_version, &state_code)?;
    let reason = reason_field(&b.reason, &guard_code)?;
    let mut approval_id = None;
    let mut new_owner: Option<Option<Uuid>> = None;
    let mut action_code = act.clone();
    match act.as_str() {
        "sm0505-1-a01" => {
            // 受理：身份、优先级、权益已核实；匹配团队；按合同日历重建时钟
            let latest_scope: Option<String> = sqlx::query_scalar(
                "SELECT result FROM svc_scope WHERE ticket_id = $1 ORDER BY revision DESC LIMIT 1",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if latest_scope.as_deref() != Some("covered") {
                return Err(ApiError::new(
                    409,
                    guard_code.clone(),
                    "受理前须核实有效服务权益（covered）",
                ));
            }
            let contract_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT contract_id FROM svc_scope WHERE ticket_id = $1 AND result = 'covered' ORDER BY revision DESC LIMIT 1",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten();
            let cat_group: Option<Uuid> =
                sqlx::query_scalar("SELECT group_id FROM svc_category WHERE id = $1")
                    .bind(t.category_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?
                    .flatten();
            let group_id = t.group_id.or(cat_group);
            if let Some(gid) = group_id {
                let active: Option<bool> =
                    sqlx::query_scalar("SELECT active FROM svc_group WHERE id = $1")
                        .bind(gid)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(ApiError::internal)?;
                if !active.unwrap_or(false) {
                    return Err(ApiError::new(409, guard_code.clone(), "匹配服务组已停用"));
                }
            } else {
                return Err(ApiError::new(409, guard_code.clone(), "未匹配到可用服务组"));
            }
            // 按原合同日历重基时钟（保留已耗时长）
            let snap = sla::resolve_sla(tx, contract_id, &t.priority, ctx.now).await?;
            let rule_id = sla::standard_rule_id(tx, &t.priority).await?;
            let clocks: Vec<(Uuid, String, String, Value, DateTime<Utc>, i64)> = sqlx::query_as(
                "SELECT id, clock_type, status, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND status IN ('running','paused','verifying')",
            )
            .bind(id)
            .fetch_all(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            for (cid, ctype, status, old_val, started_at, spent) in clocks {
                let old = ClockSnapshot::from_json(&old_val)?;
                if sla::is_accruing(&status) {
                    // 旧日历结算已耗，新规则/新日历从 now 重算剩余时限
                    let new_spent =
                        settled_spent_seconds(&old.calendar, &status, started_at, spent, ctx.now);
                    let (warn_at, due_at) = compute_warn_due(&snap, &ctype, ctx.now, new_spent);
                    sqlx::query(
                        "UPDATE svc_clock SET rule_id = $2, calendar_snapshot = $3, started_at = $4, spent_seconds = $5, warn_at = $6, due_at = $7, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
                    )
                    .bind(cid)
                    .bind(rule_id)
                    .bind(snap.to_json())
                    .bind(ctx.now)
                    .bind(new_spent)
                    .bind(warn_at)
                    .bind(due_at)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                } else {
                    // 停表状态冻结到期：仅换规则/日历快照与已耗，保留区段起点和原 warn/due
                    let settled =
                        settled_spent_seconds(&old.calendar, &status, started_at, spent, ctx.now);
                    sqlx::query(
                        "UPDATE svc_clock SET rule_id = $2, calendar_snapshot = $3, spent_seconds = $4, updated_at = $5, row_version = row_version + 1 WHERE id = $1",
                    )
                    .bind(cid)
                    .bind(rule_id)
                    .bind(snap.to_json())
                    .bind(settled)
                    .bind(ctx.now)
                    .execute(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?;
                }
            }
            sqlx::query(
                "UPDATE svc_ticket SET status = $2, accepted_at = $3, group_id = COALESCE(group_id, $4), updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(next)
            .bind(ctx.now)
            .bind(group_id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        "sm0505-1-a02" => {
            // 接单：主办且接受有效分派
            if t.owner_id != Some(emp) {
                return Err(ApiError::new(409, guard_code.clone(), "仅当前主办可接单"));
            }
            let accepted: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM svc_assignment WHERE ticket_id = $1 AND employee_id = $2 AND role = 'primary' AND status = 'accepted')",
            )
            .bind(id)
            .bind(emp)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !accepted {
                return Err(ApiError::new(409, guard_code.clone(), "未接受有效分派"));
            }
            sqlx::query(
                "UPDATE svc_ticket SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(next)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        "sm0505-1-a03" => {
            // 索取信息：主办；仅合同允许暂停解决钟
            if t.owner_id != Some(emp) {
                return Err(ApiError::new(409, guard_code.clone(), "仅主办可索取信息"));
            }
            let clock: Option<(Uuid, String, Value, DateTime<Utc>, i64)> = sqlx::query_as(
                "SELECT id, status, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            let Some((cid, cstatus, snap_val, started_at, spent)) = clock else {
                return Err(ApiError::new(409, guard_code.clone(), "缺少解决时钟"));
            };
            let snap = ClockSnapshot::from_json(&snap_val)?;
            let terms_allow = sla::contract_service_terms(tx, id)
                .await?
                .and_then(|v| v.get("allow_pause").and_then(|x| x.as_bool()))
                .unwrap_or(false);
            if !snap.rule.allow_pause && !terms_allow {
                return Err(ApiError::new(
                    409,
                    guard_code.clone(),
                    "合同不允许暂停解决计时",
                ));
            }
            if cstatus != "running" {
                return Err(ApiError::new(409, guard_code.clone(), "解决时钟不在计时中"));
            }
            let account = reanchor_clock(&snap, "resolve", &cstatus, started_at, spent, ctx.now);
            sqlx::query(
                "UPDATE svc_clock SET status = 'paused', spent_seconds = $2, started_at = $3, warn_at = $4, due_at = $5, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(cid)
            .bind(account.spent_seconds)
            .bind(ctx.now)
            .bind(account.warn_at)
            .bind(account.due_at)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO svc_pause (clock_id, kind, basis, starts_at) VALUES ($1,'input',$2,$3)",
            )
            .bind(cid)
            .bind(&reason)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE svc_ticket SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(next)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        "sm0505-1-a10" => {
            // 重派：主管；需接任人员；继承已耗时重新派单
            ensure_supervisor(tx, ctx, t.group_id, &guard_code).await?;
            let receiver = b
                .receiver_id
                .ok_or_else(|| ApiError::new(422, "05_033_EVIDENCE", "重派必须指定接任人员"))?;
            let emp_ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
            )
            .bind(receiver)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if !emp_ok {
                return Err(ApiError::new(409, guard_code.clone(), "接任人员非在职"));
            }
            let contract_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT contract_id FROM svc_scope WHERE ticket_id = $1 AND result = 'covered' ORDER BY revision DESC LIMIT 1",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten();
            let snap = sla::resolve_sla(tx, contract_id, &t.priority, ctx.now).await?;
            let rule_id = sla::standard_rule_id(tx, &t.priority).await?;
            for ctype in ["reply", "resolve"] {
                let last: Option<(i32, i32, i64)> = sqlx::query_as(
                    "SELECT round_no, revision, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = $2 ORDER BY round_no DESC, revision DESC LIMIT 1",
                )
                .bind(id)
                .bind(ctype)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                let (round_no, revision, inherited) = match last {
                    Some((r, rev, sp)) => (r, rev + 1, sp),
                    None => (1, 1, 0),
                };
                let (warn_at, due_at) = compute_warn_due(&snap, ctype, ctx.now, inherited);
                sqlx::query(
                    "INSERT INTO svc_clock (ticket_id, round_no, clock_type, revision, rule_id, calendar_snapshot, started_at, spent_seconds, warn_at, due_at, status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'running')",
                )
                .bind(id)
                .bind(round_no)
                .bind(ctype)
                .bind(revision)
                .bind(rule_id)
                .bind(snap.to_json())
                .bind(ctx.now)
                .bind(inherited)
                .bind(warn_at)
                .bind(due_at)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
            let gid = t.group_id.or(sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT group_id FROM svc_category WHERE id = $1",
            )
            .bind(t.category_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten());
            let Some(gid) = gid else {
                return Err(ApiError::new(409, guard_code.clone(), "缺少服务组无法重派"));
            };
            sqlx::query(
                "UPDATE svc_assignment SET status = 'ended', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE ticket_id = $1 AND status IN ('pending','accepted')",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "INSERT INTO svc_assignment (ticket_id, group_id, previous_id, employee_id, assigned_by, role, reason, assigned_at, status) VALUES ($1,$2,$3,$4,$5,'primary',$6,$7,'pending')",
            )
            .bind(id)
            .bind(gid)
            .bind(t.owner_id)
            .bind(receiver)
            .bind(emp)
            .bind(&reason)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE svc_ticket SET status = $2, owner_id = NULL, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(next)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            new_owner = Some(None);
            let _ = &mut approval_id;
        }
        _ => {
            // 取消 A11～A15：费用工时清楚；停止时钟并释放占用（取消单不计入权益已用）
            let open_charge: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM svc_charge WHERE ticket_id = $1 AND status IN ('pending','offered','accepted'))",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if open_charge {
                return Err(ApiError::new(409, guard_code.clone(), "收费未清不得取消"));
            }
            let pending_worklog: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM svc_worklog WHERE ticket_id = $1 AND confirmed_minutes IS NULL)",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if pending_worklog {
                return Err(ApiError::new(409, guard_code.clone(), "工时未确认不得取消"));
            }
            stop_all_clocks(tx, id, ctx.now).await?;
            sqlx::query(
                "UPDATE svc_assignment SET status = 'ended', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE ticket_id = $1 AND status IN ('pending','accepted')",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE svc_ticket SET status = $2, owner_id = NULL, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(next)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            action_code = act.clone();
        }
    }
    let history_id = write_transition(
        tx,
        ctx,
        id,
        TransitionLog {
            old_status: Some(&t.status),
            new_status: next,
            old_priority: Some(&t.priority),
            priority: &t.priority,
            reason: &reason,
            approval_id,
        },
    )
    .await?;
    let new_rv: i64 = sqlx::query_scalar("SELECT row_version FROM svc_ticket WHERE id = $1")
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let _ = next;
    let _ = new_owner;
    Ok(json!({
        "id": id,
        "status": next,
        "row_version": new_rv,
        "action_code": action_code,
        "history_id": history_id,
    }))
}

async fn stop_all_clocks(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let clocks: Vec<(Uuid, String, Value, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT id, status, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND status IN ('running','paused','verifying') FOR UPDATE",
    )
    .bind(ticket_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for (cid, status, snap_val, started_at, spent) in clocks {
        let snap = ClockSnapshot::from_json(&snap_val)?;
        let total = settled_spent_seconds(&snap.calendar, &status, started_at, spent, now);
        let excluded = excluded_seconds(&snap.calendar, &status, started_at, now);
        sqlx::query(
            "UPDATE svc_clock SET status = 'stopped', spent_seconds = $2, stopped_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(cid)
        .bind(total)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        sqlx::query(
            "UPDATE svc_pause SET ends_at = $2, excluded_seconds = $3, updated_at = $2, row_version = row_version + 1 WHERE clock_id = $1 AND ends_at IS NULL",
        )
        .bind(cid)
        .bind(now)
        .bind(excluded)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(())
}

/// 分派动作（API-05-035/036/037）。
pub async fn transition_assignment(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    if_match: Option<&str>,
    b: ActionReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    type AssignmentRow = (Uuid, Uuid, Uuid, Option<Uuid>, String, String, i64);
    let row: Option<AssignmentRow> = sqlx::query_as(
        "SELECT ticket_id, group_id, employee_id, previous_id, role, status, row_version FROM svc_assignment WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((ticket_id, group_id, emp_id, previous_id, role, status, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let act = action.to_ascii_lowercase();
    let api_no = match act.as_str() {
        "sm0508-1-a01" => "035",
        "sm0508-1-a02" => "036",
        _ => "037",
    };
    let state_code = format!("05_{api_no}_STATE");
    let guard_code = format!("05_{api_no}_GUARD");
    let next = state::assignment_next(&status, &act)
        .ok_or_else(|| ApiError::new(422, state_code.clone(), "当前状态不允许该动作"))?;
    check_version(if_match, rv, &state_code)?;
    let reason = reason_field(&b.reason, &guard_code)?;
    match act.as_str() {
        "sm0508-1-a01" => {
            if emp_id != emp {
                return Err(ApiError::new(409, guard_code.clone(), "仅受派人可接收分派"));
            }
            // 同事务交接：终止原主办记录，锁新主办；不重置 SLA
            sqlx::query(
                "UPDATE svc_assignment SET status = 'ended', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE ticket_id = $1 AND id <> $3 AND status = 'accepted' AND role = 'primary'",
            )
            .bind(ticket_id)
            .bind(ctx.now)
            .bind(id)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE svc_assignment SET status = 'accepted', accepted_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if role == "primary" {
                sqlx::query(
                    "UPDATE svc_ticket SET owner_id = $2, group_id = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(ticket_id)
                .bind(emp_id)
                .bind(group_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            } else {
                sqlx::query(
                    "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(ticket_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
        }
        "sm0508-1-a02" => {
            if emp_id != emp {
                return Err(ApiError::new(409, guard_code.clone(), "仅受派人可退回分派"));
            }
            sqlx::query(
                "UPDATE svc_assignment SET status = 'declined', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if let Some(lead) =
                sqlx::query_scalar::<_, Uuid>("SELECT lead_id FROM svc_group WHERE id = $1")
                    .bind(group_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(ApiError::internal)?
                && let Some(acc) = account_for_employee(tx, lead).await?
            {
                notify_account(
                    tx,
                    NotifyAccount {
                        object_type: "svc_assignment",
                        object_id: id,
                        node_key: "svc_assignment_declined",
                        round_no: 1,
                        account_id: acc,
                        title: "分派被退回，请重新派单",
                        urgency: 2,
                        due_at: None,
                    },
                )
                .await?;
            }
            sqlx::query(
                "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(ticket_id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        _ => {
            ensure_supervisor(tx, ctx, Some(group_id), &guard_code).await?;
            sqlx::query(
                "UPDATE svc_assignment SET status = 'ended', ended_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(id)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if status == "accepted" && role == "primary" {
                sqlx::query(
                    "UPDATE svc_ticket SET owner_id = NULL, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND owner_id = $3",
                )
                .bind(ticket_id)
                .bind(ctx.now)
                .bind(emp_id)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            } else {
                sqlx::query(
                    "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
                )
                .bind(ticket_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
            }
        }
    }
    let audit_id = hope_iam::write_audit(
        tx,
        ctx,
        "svc_assignment.transition",
        "svc_assignment",
        Some(id),
        Some(json!({"status": status, "previous_id": previous_id})),
        Some(json!({"status": next, "action": act, "reason": reason})),
    )
    .await?;
    let _ = role;
    Ok(json!({
        "id": id,
        "status": next,
        "row_version": rv + 1,
        "action_code": act,
        "history_id": audit_id,
    }))
}

/// 商务确认流转（API-05-038/039/040）。
pub async fn transition_charge(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    action: &str,
    if_match: Option<&str>,
    b: ActionReq,
) -> AppResult<Value> {
    let _emp = actor_emp(ctx)?;
    let row: Option<(Uuid, String, i64)> = sqlx::query_as(
        "SELECT ticket_id, status, row_version FROM svc_charge WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((ticket_id, status, rv)) = row else {
        return Err(ApiError::not_found());
    };
    let mut act = action.to_ascii_lowercase();
    if act == "sm0517-1-a05" && status == "offered" {
        act = "sm0517-1-a06".to_string();
    }
    let api_no = match act.as_str() {
        "sm0517-1-a01" => "038",
        "sm0517-1-a04" => "039",
        _ => "040",
    };
    let state_code = format!("05_{api_no}_STATE");
    let guard_code = format!("05_{api_no}_GUARD");
    check_version(if_match, rv, &state_code)?;
    let reason = reason_field(&b.reason, &guard_code)?;
    if !matches!(
        status.as_str(),
        "draft" | "pending" | "accepted" | "offered"
    ) {
        return Err(ApiError::new(422, state_code, "当前状态不允许该动作"));
    }
    // B5 S0（TBD-94 A）：05-038 送审只执行 A01 进入 pending，禁止凭 approval_id 直达 offered 或消费审批；
    // approval_id 仅做只读四元组+快照校验；审批通过后的 a02 由模块 10 批后执行器消费并推进。
    if let Some(aid) = b.approval_id
        && act == "sm0517-1-a01"
    {
        let target = hope_core::TargetObject {
            resource: "svc_charge",
            id,
            owner_account_id: Some(ctx.principal.account_id),
            owner_employee_id: ctx.principal.employee_id,
            entity_id: ctx.principal.entity_id,
            site_id: ctx.principal.site_id,
            customer_id: None,
            ..Default::default()
        };
        let binding = hope_iam::service::ApprovalBinding {
            resource: "svc_charge",
            object_id: id,
            action: "sm0517-1-a02",
            source_version: rv,
            target: Some(target),
        };
        hope_iam::validate_approval_readonly(
            tx,
            ctx.principal,
            Some(aid),
            &binding,
            "05_038_EVIDENCE",
            ctx.now,
        )
        .await?;
    }
    let approval_id: Option<Uuid> = None;
    let has_approved = false;
    let next = state::charge_next(&status, &act, has_approved)
        .ok_or_else(|| ApiError::new(422, state_code.clone(), "当前状态不允许该动作"))?;
    if act == "sm0517-1-a01" {
        sqlx::query(
            "UPDATE svc_charge SET status = $2, approval_id = COALESCE($3, approval_id), updated_at = $4, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(next)
        .bind(approval_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    } else {
        sqlx::query(
            "UPDATE svc_charge SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(id)
        .bind(next)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    sqlx::query(
        "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let audit_id = hope_iam::write_audit(
        tx,
        ctx,
        "svc_charge.transition",
        "svc_charge",
        Some(id),
        Some(json!({"status": status})),
        Some(json!({"status": next, "action": act, "reason": reason, "approval_id": approval_id})),
    )
    .await?;
    Ok(json!({
        "id": id,
        "status": next,
        "row_version": rv + 1,
        "action_code": act,
        "history_id": audit_id,
    }))
}

/// API-05-079 工单回访登记（工单主管，限获派工单）。
pub async fn rating_callback(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    id: Uuid,
    if_match: Option<&str>,
    b: CallbackReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    type RatingCallbackRow = (
        Option<Uuid>,
        Option<DateTime<Utc>>,
        i64,
        DateTime<Utc>,
        Uuid,
        Option<Uuid>,
    );
    let row: Option<RatingCallbackRow> = sqlx::query_as(
            "SELECT r.callback_id, r.callback_at, r.row_version, r.created_at, s.ticket_id, t.group_id FROM svc_rating r JOIN svc_solution s ON s.id = r.solution_id JOIN svc_ticket t ON t.id = s.ticket_id WHERE r.id = $1 FOR UPDATE OF r",
        )
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let Some((cb_id, _cb_at, rv, created_at, ticket_id, group_id)) = row else {
        return Err(ApiError::not_found());
    };
    check_version(if_match, rv, "05_079_CALLBACK_TIME")?;
    ensure_supervisor(tx, ctx, group_id, "05_079_CALLBACK_TIME").await?;
    if cb_id.is_some() {
        return Err(ApiError::new(409, "05_079_CALLBACK_DONE", "该评价已回访"));
    }
    if b.callback_at < created_at || b.callback_at > ctx.now {
        return Err(ApiError::new(
            422,
            "05_079_CALLBACK_TIME",
            "回访时间须在评价之后且不晚于当前时间",
        ));
    }
    let result = text_field("callback_result", &b.callback_result, 1, 2000)?;
    sqlx::query(
        "UPDATE svc_rating SET callback_id = $2, callback_at = $3, callback_result = $4, updated_at = $5, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(id)
    .bind(emp)
    .bind(b.callback_at)
    .bind(&result)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_rating.callback",
        "svc_rating",
        Some(id),
        None,
        Some(crate::redacted_value(&json!({"ticket_id": ticket_id, "callback_at": b.callback_at, "callback_result": result}))),
    )
    .await?;
    Ok(json!({"callback_id": emp, "callback": "done", "row_version": rv + 1}))
}
