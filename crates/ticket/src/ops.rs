use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::models::*;
use crate::service::{
    NotifyAccount, TransitionLog, account_for_employee, actor_emp, check_version,
    is_admin_or_manager, notify_account, portal_ticket_for_customer, stop_reply_clock_pub,
    text_field, ticket_row, write_transition,
};
use crate::sla::{
    self, ClockSnapshot, auto_close_deadline, compute_warn_due, excluded_seconds, reanchor_clock,
    settled_spent_seconds,
};
use crate::{parse_money, require_text};

fn money_equal(a: &str, b: &bigdecimal::BigDecimal) -> bool {
    a.parse::<f64>()
        .ok()
        .zip(Some(b.clone()))
        .is_some_and(|(x, y)| {
            let diff = (x - y.to_string().parse::<f64>().unwrap_or(-1.0)).abs();
            diff < 0.005
        })
}

/// API-05-010 登记服务工时（待确认，核准分钟才可扣减权益）。
pub async fn create_worklog(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: WorklogReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_010_WORKLOG_OVERLAP")?;
    let content = text_field("content", &b.content, 1, 1000)?;
    if b.ends_at <= b.starts_at {
        return Err(ApiError::invalid_field("ends_at", "结束时间须晚于开始时间"));
    }
    if b.ends_at > ctx.now + Duration::minutes(5) {
        return Err(ApiError::invalid_field("ends_at", "工时不得登记到未来"));
    }
    if !matches!(t.status.as_str(), "working" | "input" | "verify") {
        return Err(ApiError::state_conflict(
            "05_010_WORKLOG_OVERLAP",
            "当前状态不可登记工时",
        ));
    }
    let is_participant = t.owner_id == Some(emp)
        || sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM svc_assignment WHERE ticket_id = $1 AND employee_id = $2 AND status IN ('pending','accepted'))",
        )
        .bind(ticket_id)
        .bind(emp)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if !is_participant && !is_admin_or_manager(tx, ctx).await? {
        return Err(ApiError::new(
            403,
            "05_010_WORKLOG_OVERLAP",
            "仅本单承办人可登记工时",
        ));
    }
    let overlap: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM svc_worklog w WHERE w.employee_id = $1 AND w.starts_at < $3 AND w.ends_at > $2)",
    )
    .bind(emp)
    .bind(b.starts_at)
    .bind(b.ends_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if overlap {
        return Err(ApiError::state_conflict(
            "05_010_WORKLOG_OVERLAP",
            "工时与已有记录重叠",
        ));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_worklog (id, ticket_id, employee_id, starts_at, ends_at, content) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(ticket_id)
    .bind(emp)
    .bind(b.starts_at)
    .bind(b.ends_at)
    .bind(&content)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_worklog.create",
        "svc_worklog",
        Some(id),
        None,
        Some(json!({"ticket_id": ticket_id, "employee_id": emp, "minutes": (b.ends_at - b.starts_at).num_minutes(), "content": crate::redact_text(&content)})),
    )
    .await?;
    Ok(json!({"worklog_id": id}))
}

/// API-05-011 客户确认远程协助范围。
pub async fn portal_remote(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: RemoteGrantReq,
) -> AppResult<Value> {
    let (t, _) = portal_ticket_for_customer(tx, ctx, ticket_id, "05_011_REMOTE_SCOPE").await?;
    check_version(if_match, t.row_version, "05_011_REMOTE_SCOPE")?;
    if matches!(t.status.as_str(), "closed" | "cancelled") {
        return Err(ApiError::state_conflict(
            "05_011_REMOTE_SCOPE",
            "终态工单不可授权",
        ));
    }
    if b.ends_at <= b.starts_at || b.ends_at <= ctx.now {
        return Err(ApiError::state_conflict(
            "05_011_REMOTE_SCOPE",
            "授权时段非法或已过期",
        ));
    }
    let scopes: Vec<String> = b
        .scope
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().count() <= 120)
        .collect();
    if scopes.is_empty() || scopes.len() != b.scope.len() {
        return Err(ApiError::state_conflict(
            "05_011_REMOTE_SCOPE",
            "允许操作清单不可为空且每项≤120字",
        ));
    }
    let emp_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(b.employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let handler: bool = t.owner_id == Some(b.employee_id)
        || sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM svc_assignment WHERE ticket_id = $1 AND employee_id = $2 AND status IN ('pending','accepted'))",
        )
        .bind(ticket_id)
        .bind(b.employee_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if !emp_ok || !handler {
        return Err(ApiError::state_conflict(
            "05_011_REMOTE_SCOPE",
            "被授权工程师须为本单处理人",
        ));
    }
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_remote (id, ticket_id, env_id, employee_id, granted_by, scope, starts_at, ends_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(ticket_id)
    .bind(b.env_id)
    .bind(b.employee_id)
    .bind(ctx.principal.account_id)
    .bind(scopes.join(","))
    .bind(b.starts_at)
    .bind(b.ends_at)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_remote.create",
        "svc_remote",
        Some(id),
        None,
        Some(json!({"ticket_id": ticket_id, "env_id": b.env_id, "employee_id": b.employee_id, "scope": scopes})),
    )
    .await?;
    Ok(json!({"grant_id": id}))
}

/// API-05-012 客户确认额外服务费（金额须与报价版本一致）。
pub async fn portal_charge_confirm(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: ChargeConfirmReq,
) -> AppResult<Value> {
    let (t, _) = portal_ticket_for_customer(tx, ctx, ticket_id, "05_012_CHARGE_CHANGED").await?;
    check_version(if_match, t.row_version, "05_012_CHARGE_CHANGED")?;
    let amount = parse_money("amount", &b.amount)?;
    let charge: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT id, amount::text, status FROM svc_charge WHERE id = $1 AND ticket_id = $2 FOR UPDATE",
    )
    .bind(b.charge_id)
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((cid, charge_amount, status)) = charge else {
        return Err(ApiError::new(
            409,
            "05_012_CHARGE_CHANGED",
            "收费版本不存在",
        ));
    };
    if status != "offered" || !money_equal(&charge_amount, &amount) {
        return Err(ApiError::new(
            409,
            "05_012_CHARGE_CHANGED",
            "报价版本已变更或金额不一致",
        ));
    }
    sqlx::query(
        "UPDATE svc_charge SET status = 'accepted', confirmed_by = $2, confirmed_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(cid)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_charge.portal_confirm",
        "svc_charge",
        Some(cid),
        Some(json!({"status": status})),
        Some(json!({"status": "accepted", "amount": crate::money(&amount), "confirmed_by": ctx.principal.account_id})),
    )
    .await?;
    Ok(json!({"confirmed_at": ctx.now}))
}

/// API-05-013 主办提交解决方案（必需子单完成；暂止解决钟；计算自动关闭期限）。
pub async fn submit_solution(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: SolutionReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_013_CHILD_OPEN")?;
    if t.status != "working" || t.owner_id != Some(emp) {
        return Err(ApiError::new(
            409,
            "05_013_CHILD_OPEN",
            "仅主办在 working 状态可提交解决",
        ));
    }
    let cause = text_field("cause", &b.cause, 1, 1000)?;
    let solution = text_field("solution", &b.solution, 1, 4000)?;
    let verification = text_field("verification", &b.verification, 1, 2000)?;
    if let Some(pid) = b.proof_id {
        let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sys_file WHERE id = $1)")
            .bind(pid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::invalid_field("proof_id", "验证凭据不存在"));
        }
    }
    let open_children: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM svc_link l JOIN svc_ticket c ON c.id = l.related_id WHERE l.ticket_id = $1 AND l.mandatory AND c.status <> 'closed'",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if open_children > 0 {
        return Err(ApiError::new(
            409,
            "05_013_CHILD_OPEN",
            format!("必需子单尚有 {open_children} 个未完成"),
        ));
    }
    // 反馈前不自动关闭：P1、投诉分类、争议权益、未清收费、合同要求人工确认
    let complaint: bool = sqlx::query_scalar("SELECT complaint FROM svc_category WHERE id = $1")
        .bind(t.category_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    let latest_scope: Option<String> = sqlx::query_scalar(
        "SELECT result FROM svc_scope WHERE ticket_id = $1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let open_charge: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM svc_charge WHERE ticket_id = $1 AND status IN ('pending','offered','accepted'))",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let snap = shortest_snapshot(tx, ticket_id).await?;
    let mut allowed_auto = !(t.priority == "P1"
        || complaint
        || latest_scope.as_deref() == Some("disputed")
        || open_charge
        || !snap.rule.auto_close
        || snap.rule.manual_confirm);
    if allowed_auto && t.priority == "P1" {
        allowed_auto = false;
    }
    let close_due = if allowed_auto {
        let (due, _remind) = auto_close_deadline(&snap, ctx.now);
        Some(due)
    } else {
        None
    };
    let round: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(round_no), 0) + 1 FROM svc_solution WHERE ticket_id = $1",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let sid = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_solution (id, ticket_id, round_no, cause, solution, release_id, verification, proof_id, proposed_at, close_due) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(sid)
    .bind(ticket_id)
    .bind(round)
    .bind(&cause)
    .bind(&solution)
    .bind(b.release_id)
    .bind(&verification)
    .bind(b.proof_id)
    .bind(ctx.now)
    .bind(close_due)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 解决钟 running → verifying（暂止），期间禁暂停
    let clock: Option<(Uuid, Value, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT id, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' AND status = 'running' ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some((cid, snap_val, started_at, spent)) = clock {
        let snap = ClockSnapshot::from_json(&snap_val)?;
        // 统一时间账户：running 结算至提交时刻后停表冻结到期（due_at 不变），等待客户时段单列
        let account = reanchor_clock(&snap, "resolve", "running", started_at, spent, ctx.now);
        sqlx::query(
            "UPDATE svc_clock SET status = 'verifying', spent_seconds = $2, started_at = $3, warn_at = $4, due_at = $5, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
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
            "INSERT INTO svc_pause (clock_id, kind, basis, starts_at) VALUES ($1,'verify',$2,$3) ON CONFLICT (clock_id, starts_at) DO UPDATE SET kind = 'verify', basis = EXCLUDED.basis, ends_at = NULL, excluded_seconds = 0, updated_at = EXCLUDED.starts_at, row_version = svc_pause.row_version + 1",
        )
        .bind(cid)
        .bind(format!("提交方案第 {round} 轮，等待客户确认"))
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    write_transition(
        tx,
        ctx,
        ticket_id,
        TransitionLog {
            old_status: Some("working"),
            new_status: "verify",
            old_priority: Some(&t.priority),
            priority: &t.priority,
            reason: "提交解决方案",
            approval_id: None,
        },
    )
    .await?;
    sqlx::query(
        "UPDATE svc_ticket SET status = 'verify', feedback_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(close_due.unwrap_or(ctx.now + Duration::days(3)))
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_solution.create",
        "svc_solution",
        Some(sid),
        None,
        Some(crate::redacted_value(&json!({
            "ticket_id": ticket_id,
            "round_no": round,
            "cause": cause,
            "solution": solution,
            "verification": verification,
            "auto_close_allowed": allowed_auto,
            "close_due": close_due,
        }))),
    )
    .await?;
    Ok(json!({"solution_id": sid, "close_due": close_due}))
}

async fn shortest_snapshot(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
) -> AppResult<ClockSnapshot> {
    let val: Option<Value> = sqlx::query_scalar(
        "SELECT calendar_snapshot FROM svc_clock WHERE ticket_id = $1 ORDER BY round_no DESC, revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    match val {
        Some(v) => ClockSnapshot::from_json(&v),
        None => Ok(ClockSnapshot {
            calendar: sla::CalendarSnapshot::standard(),
            rule: sla::RuleSnapshot {
                policy: "standard".to_string(),
                revision: 1,
                priority: "P3".to_string(),
                reply_minutes: 120,
                resolve_minutes: 1080,
                allow_pause: false,
                warn_rate: 0.8,
                auto_close: true,
                auto_close_days: 3,
                manual_confirm: false,
                contract_id: None,
                version_id: None,
            },
            source: "default".to_string(),
        }),
    }
}

/// API-05-014 客户反馈解决结果（确认关闭 / 退回续计）。
pub async fn portal_feedback(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: FeedbackReq,
) -> AppResult<Value> {
    let (t, _) = portal_ticket_for_customer(tx, ctx, ticket_id, "05_014_SOLUTION_STALE").await?;
    check_version(if_match, t.row_version, "05_014_SOLUTION_STALE")?;
    if t.status != "verify" {
        return Err(ApiError::new(
            409,
            "05_014_SOLUTION_STALE",
            "工单不在待确认状态",
        ));
    }
    let sol: Option<(Uuid, DateTime<Utc>, String)> = sqlx::query_as(
        "SELECT id, proposed_at, COALESCE(close_type, 'waiting') FROM svc_solution WHERE id = $1 AND ticket_id = $2 AND response IS NULL FOR UPDATE",
    )
    .bind(b.solution_id)
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((sid, _proposed, just)) = sol else {
        return Err(ApiError::new(
            409,
            "05_014_SOLUTION_STALE",
            "方案轮次已变更或已反馈",
        ));
    };
    if just != "waiting" {
        return Err(ApiError::new(
            409,
            "05_014_SOLUTION_STALE",
            "方案轮次已失效",
        ));
    }
    let _ = require_text("reason", b.reason.as_deref().unwrap_or(""), 0, 1000);
    if b.resolved {
        let reason_text = b
            .reason
            .as_deref()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        sqlx::query(
            "UPDATE svc_solution SET response = 'confirmed', customer_id = $2, closed_at = $3, close_type = 'confirmed', close_reason = $4, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(sid)
        .bind(ctx.principal.account_id)
        .bind(ctx.now)
        .bind(if reason_text.is_empty() { "客户确认解决" } else { &reason_text })
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        stop_resolve_clock(tx, ticket_id, "verifying", ctx.now).await?;
        stop_reply_clock_pub(tx, ticket_id, ctx.now).await?;
        write_transition(
            tx,
            ctx,
            ticket_id,
            TransitionLog {
                old_status: Some("verify"),
                new_status: "closed",
                old_priority: Some(&t.priority),
                priority: &t.priority,
                reason: "客户确认关闭",
                approval_id: None,
            },
        )
        .await?;
        sqlx::query(
            "UPDATE svc_ticket SET status = 'closed', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ticket_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        Ok(json!({"status": "closed"}))
    } else {
        let reason_text = b.reason.as_deref().map(|s| s.trim()).unwrap_or("");
        if reason_text.is_empty() {
            return Err(ApiError::invalid_field("reason", "退回必须填写原因"));
        }
        let reason_text = text_field("reason", reason_text, 1, 1000)?;
        sqlx::query(
            "UPDATE svc_solution SET response = 'returned', customer_id = $2, close_type = 'returned', close_reason = $3, updated_at = $4, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(sid)
        .bind(ctx.principal.account_id)
        .bind(&reason_text)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        // verifying → running：续计耗时
        let clock: Option<(Uuid, Value, DateTime<Utc>, i64)> = sqlx::query_as(
            "SELECT id, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' AND status = 'verifying' ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
        )
        .bind(ticket_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some((cid, snap_val, started_at, spent)) = clock {
            let snap = ClockSnapshot::from_json(&snap_val)?;
            // 统一时间账户：verifying 等待时段不计入已耗；退回后按剩余时限继续
            let account = reanchor_clock(&snap, "resolve", "verifying", started_at, spent, ctx.now);
            let excluded = excluded_seconds(&snap.calendar, "verifying", started_at, ctx.now);
            sqlx::query(
                "UPDATE svc_pause SET ends_at = $2, excluded_seconds = $3, updated_at = $2, row_version = row_version + 1 WHERE clock_id = $1 AND ends_at IS NULL",
            )
            .bind(cid)
            .bind(ctx.now)
            .bind(excluded)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            sqlx::query(
                "UPDATE svc_clock SET status = 'running', started_at = $2, spent_seconds = $3, warn_at = $4, due_at = $5, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
            )
            .bind(cid)
            .bind(ctx.now)
            .bind(account.spent_seconds)
            .bind(account.warn_at)
            .bind(account.due_at)
            .execute(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        }
        write_transition(
            tx,
            ctx,
            ticket_id,
            TransitionLog {
                old_status: Some("verify"),
                new_status: "working",
                old_priority: Some(&t.priority),
                priority: &t.priority,
                reason: &format!("客户退回：{reason_text}"),
                approval_id: None,
            },
        )
        .await?;
        sqlx::query(
            "UPDATE svc_ticket SET status = 'working', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ticket_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        Ok(json!({"status": "working"}))
    }
}

async fn stop_resolve_clock(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
    from: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let clock: Option<(Uuid, Value, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT id, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' AND status = $2 ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(ticket_id)
    .bind(from)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some((cid, snap_val, started_at, spent)) = clock {
        let snap = ClockSnapshot::from_json(&snap_val)?;
        let total = settled_spent_seconds(&snap.calendar, from, started_at, spent, now);
        let excluded = excluded_seconds(&snap.calendar, from, started_at, now);
        sqlx::query(
            "UPDATE svc_pause SET ends_at = $2, excluded_seconds = $3, updated_at = $2, row_version = row_version + 1 WHERE clock_id = $1 AND ends_at IS NULL",
        )
        .bind(cid)
        .bind(now)
        .bind(excluded)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        sqlx::query(
            "UPDATE svc_clock SET status = 'stopped', spent_seconds = $2, stopped_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(cid)
        .bind(total)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(())
}

/// API-05-015 申请原问题重开（7 自然日内同问题，继承已耗时长，不重复扣次）。
pub async fn portal_reopen(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: ReopenReq,
) -> AppResult<Value> {
    let (t, _) =
        portal_ticket_for_customer(tx, ctx, ticket_id, "05_015_NEW_TICKET_REQUIRED").await?;
    check_version(if_match, t.row_version, "05_015_NEW_TICKET_REQUIRED")?;
    if t.status != "closed" {
        return Err(ApiError::state_conflict(
            "05_015_NEW_TICKET_REQUIRED",
            "仅已关闭工单可申请重开",
        ));
    }
    let reason = text_field("reason", &b.reason, 1, 1000)?;
    type SolutionRow = (Uuid, Option<DateTime<Utc>>, String, Option<String>);
    let latest: Option<SolutionRow> = sqlx::query_as(
        "SELECT id, closed_at, COALESCE(close_type, ''), response FROM svc_solution WHERE ticket_id = $1 ORDER BY round_no DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((sid, closed_at, _ctype, response)) = latest else {
        return Err(ApiError::new(
            422,
            "05_015_NEW_TICKET_REQUIRED",
            "无结案记录，须新建关联工单",
        ));
    };
    if sid != b.solution_id || response.as_deref() != Some("confirmed") {
        return Err(ApiError::new(
            422,
            "05_015_NEW_TICKET_REQUIRED",
            "与原结案轮次不符，须新建工单",
        ));
    }
    let closed_at = closed_at.unwrap_or(t.submitted_at);
    if ctx.now - closed_at > Duration::days(7) {
        return Err(ApiError::new(
            422,
            "05_015_NEW_TICKET_REQUIRED",
            "超过七自然日，须新建关联工单",
        ));
    }
    // 主办可用：在职且未离职
    let owner_available = if let Some(oid) = t.owner_id {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
        )
        .bind(oid)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        false
    };
    let (new_status, action_code) = if owner_available {
        ("working", "sm0505-1-a09")
    } else {
        ("queued", "sm0505-1-a10")
    };
    let snap = shortest_snapshot(tx, ticket_id).await?;
    let rule_id = sla::standard_rule_id(tx, &t.priority).await?;
    // 新版本时钟继承已耗时长（同 round_no/type，revision+1）
    let latest_sol_round: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(round_no), 1) FROM svc_solution WHERE ticket_id = $1",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for ctype in ["reply", "resolve"] {
        let last: Option<(Uuid, i32, i32, i64)> = sqlx::query_as(
            "SELECT id, round_no, revision, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = $2 ORDER BY round_no DESC, revision DESC LIMIT 1",
        )
        .bind(ticket_id)
        .bind(ctype)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        let (round_no, revision, inherited) = match last {
            Some((_, r, rev, sp)) => (r, rev + 1, sp),
            None => (latest_sol_round, 1, 0),
        };
        let (warn_at, due_at) = compute_warn_due(&snap, ctype, ctx.now, inherited);
        let status = "running";
        sqlx::query(
            "INSERT INTO svc_clock (ticket_id, round_no, clock_type, revision, rule_id, calendar_snapshot, started_at, spent_seconds, warn_at, due_at, status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(ticket_id)
        .bind(round_no)
        .bind(ctype)
        .bind(revision)
        .bind(rule_id)
        .bind(snap.to_json())
        .bind(ctx.now)
        .bind(inherited)
        .bind(warn_at)
        .bind(due_at)
        .bind(status)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    sqlx::query("UPDATE svc_solution SET reopened_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1")
        .bind(sid)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    write_transition(
        tx,
        ctx,
        ticket_id,
        TransitionLog {
            old_status: Some("closed"),
            new_status,
            old_priority: Some(&t.priority),
            priority: &t.priority,
            reason: &format!("客户重开（{action_code}）：{reason}"),
            approval_id: None,
        },
    )
    .await?;
    if owner_available {
        sqlx::query(
            "UPDATE svc_ticket SET status = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ticket_id)
        .bind(new_status)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    } else {
        sqlx::query(
            "UPDATE svc_ticket SET status = $2, owner_id = NULL, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ticket_id)
        .bind(new_status)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if let Some(lead) = group_lead(tx, t.group_id).await?
            && let Some(acc) = account_for_employee(tx, lead).await?
        {
            notify_account(
                tx,
                NotifyAccount {
                    object_type: "svc_ticket",
                    object_id: ticket_id,
                    node_key: "svc_reopen_reassign",
                    round_no: latest_sol_round,
                    account_id: acc,
                    title: &format!("重开工单需重新派单：{}", t.title),
                    urgency: 2,
                    due_at: None,
                },
            )
            .await?;
        }
    }
    Ok(json!({"status": new_status}))
}

async fn group_lead(
    tx: &mut Transaction<'_, Postgres>,
    group_id: Option<Uuid>,
) -> AppResult<Option<Uuid>> {
    let Some(gid) = group_id else {
        return Ok(None);
    };
    let lead: Option<Uuid> = sqlx::query_scalar("SELECT lead_id FROM svc_group WHERE id = $1")
        .bind(gid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(lead)
}

/// API-05-016 提交服务评价（客户，仅已关闭轮次一次；低分转主管回访）。
pub async fn portal_rating(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: RatingReq,
) -> AppResult<Value> {
    let (t, _) = portal_ticket_for_customer(tx, ctx, ticket_id, "05_016_RATED").await?;
    check_version(if_match, t.row_version, "05_016_RATED")?;
    for (k, v) in [
        ("attitude", b.attitude),
        ("speed", b.speed),
        ("outcome", b.outcome),
        ("overall", b.overall),
    ] {
        if !(1..=5).contains(&v) {
            return Err(ApiError::invalid_field(k, "评分须在 1 至 5"));
        }
    }
    let comment = b
        .comment
        .as_deref()
        .map(|v| text_field("comment", v, 0, 1000))
        .transpose()?;
    let sol: Option<(Uuid, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT id, closed_at FROM svc_solution WHERE id = $1 AND ticket_id = $2")
            .bind(b.solution_id)
            .bind(ticket_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((sid, closed_at)) = sol else {
        return Err(ApiError::new(409, "05_016_RATED", "结案轮次不存在"));
    };
    if closed_at.is_none() {
        return Err(ApiError::new(409, "05_016_RATED", "仅已关闭轮次可评价"));
    }
    let already: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM svc_rating WHERE solution_id = $1)")
            .bind(sid)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    if already {
        return Err(ApiError::new(409, "05_016_RATED", "该轮次已评价"));
    }
    let rid = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_rating (id, solution_id, author_id, attitude, speed, outcome, overall, comment, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$9)",
    )
    .bind(rid)
    .bind(sid)
    .bind(ctx.principal.account_id)
    .bind(b.attitude)
    .bind(b.speed)
    .bind(b.outcome)
    .bind(b.overall)
    .bind(&comment)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    // 低分（≤2）自动生成主管回访任务
    if b.overall <= 2
        && let Some(lead) = group_lead(tx, t.group_id).await?
        && let Some(acc) = account_for_employee(tx, lead).await?
    {
        notify_account(
            tx,
            NotifyAccount {
                object_type: "svc_rating",
                object_id: rid,
                node_key: "svc_rating_callback",
                round_no: 1,
                account_id: acc,
                title: &format!("低分评价待回访（{}/5）：{}", b.overall, t.title),
                urgency: 3,
                due_at: None,
            },
        )
        .await?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_rating.create",
        "svc_rating",
        Some(rid),
        None,
        Some(json!({"ticket_id": ticket_id, "solution_id": sid, "overall": b.overall})),
    )
    .await?;
    Ok(json!({"rating_id": rid}))
}

/// API-05-017 客服发起收费确认（争议不直接收费；生成草稿版本）。
pub async fn create_charge(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: ChargeReq,
) -> AppResult<Value> {
    let _emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_017_DISPUTE")?;
    ensure_charge_supervisor(tx, ctx, t.group_id).await?;
    if matches!(t.status.as_str(), "cancelled") {
        return Err(ApiError::state_conflict(
            "05_017_DISPUTE",
            "已取消工单不可收费",
        ));
    }
    let latest_scope: Option<String> = sqlx::query_scalar(
        "SELECT result FROM svc_scope WHERE ticket_id = $1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if latest_scope.as_deref() == Some("disputed") {
        return Err(ApiError::state_conflict(
            "05_017_DISPUTE",
            "权益存在争议，争议不可直接收费",
        ));
    }
    let scope = text_field("scope", &b.scope, 1, 800)?;
    let amount = parse_money("amount", &b.amount)?;
    let rev: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM svc_charge WHERE ticket_id = $1",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_charge (id, ticket_id, revision, scope, amount, opportunity_id, line_id, status) VALUES ($1,$2,$3,$4,$5,$6,$7,'draft')",
    )
    .bind(id)
    .bind(ticket_id)
    .bind(rev)
    .bind(&scope)
    .bind(&amount)
    .bind(b.opportunity_id)
    .bind(b.line_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    sqlx::query(
        "UPDATE svc_ticket SET updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_charge.create",
        "svc_charge",
        Some(id),
        None,
        Some(json!({"ticket_id": ticket_id, "revision": rev, "amount": crate::money(&amount), "scope": scope})),
    )
    .await?;
    Ok(json!({"id": id, "revision": rev}))
}

async fn ensure_charge_supervisor(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    group_id: Option<Uuid>,
) -> AppResult<()> {
    crate::service::ensure_supervisor(tx, ctx, group_id, "05_017_DISPUTE").await
}
