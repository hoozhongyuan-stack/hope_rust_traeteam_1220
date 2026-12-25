use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Realm, TargetObject};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::models::*;
use crate::sla::{
    self, ClockSnapshot, compute_warn_due, excluded_seconds, reanchor_clock, settled_spent_seconds,
};
use crate::state;
use crate::{contains_credential, require_text, ticket_no};

pub(crate) fn text_field(field: &str, raw: &str, min: usize, max: usize) -> AppResult<String> {
    let v = raw.trim();
    require_text(field, v, min, max)?;
    if contains_credential(v) {
        return Err(ApiError::invalid_field(
            field,
            "描述不得包含账号密码、密钥或令牌等凭据",
        ));
    }
    Ok(v.to_string())
}

pub(crate) fn actor_emp(ctx: &WriteCtx<'_>) -> AppResult<Uuid> {
    ctx.principal
        .employee_id
        .ok_or_else(|| ApiError::forbidden("当前账号未绑定有效员工身份"))
}

pub(crate) fn reason_field(raw: &str, code: &str) -> AppResult<String> {
    let v = raw.trim();
    if v.is_empty() || v.chars().count() > 500 {
        return Err(ApiError::state_conflict(
            code,
            "办理原因必填且不超过 500 字",
        ));
    }
    if contains_credential(v) {
        return Err(ApiError::state_conflict(code, "办理原因不得包含凭据"));
    }
    Ok(v.to_string())
}

pub(crate) fn check_version(if_match: Option<&str>, current: i64, code: &str) -> AppResult<()> {
    hope_iam::check_if_match(true, if_match, current).map_err(|mut e| {
        if e.status == 422 {
            e.code = code.to_string();
        }
        e
    })
}

pub(crate) async fn is_admin_or_manager(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
) -> AppResult<bool> {
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM iam_binding b JOIN iam_role r ON r.id = b.role_id WHERE b.account_id = $1 AND b.revoked_at IS NULL AND (b.ends_at IS NULL OR b.ends_at > $2) AND b.starts_at <= $2 AND r.active AND r.code IN ('org_admin', 'sales_manager'))",
    )
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(ok)
}

pub(crate) async fn ensure_supervisor(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    group_id: Option<Uuid>,
    code: &str,
) -> AppResult<()> {
    if is_admin_or_manager(tx, ctx).await? {
        return Ok(());
    }
    let Some(emp) = ctx.principal.employee_id else {
        return Err(ApiError::new(403, code, "仅服务主管可办理"));
    };
    let Some(gid) = group_id else {
        return Ok(());
    };
    let lead: Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT lead_id, dept_id FROM svc_group WHERE id = $1")
            .bind(gid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((lead_id, dept_id)) = lead else {
        return Err(ApiError::new(403, code, "仅服务主管可办理"));
    };
    if lead_id == emp {
        return Ok(());
    }
    let head: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_head h WHERE h.employee_id = $1 AND h.dept_id = $2 AND h.starts_at <= $3 AND (h.ends_at IS NULL OR h.ends_at > $3))",
    )
    .bind(emp)
    .bind(dept_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if head {
        return Ok(());
    }
    Err(ApiError::new(403, code, "仅服务主管可办理"))
}

pub(crate) async fn account_for_employee(
    tx: &mut Transaction<'_, Postgres>,
    emp: Uuid,
) -> AppResult<Option<Uuid>> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM iam_account WHERE employee_id = $1 AND realm = 'staff' AND state = 'active' ORDER BY created_at LIMIT 1",
    )
    .bind(emp)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(id)
}

pub(crate) struct NotifyAccount<'a> {
    pub object_type: &'a str,
    pub object_id: Uuid,
    pub node_key: &'a str,
    pub round_no: i32,
    pub account_id: Uuid,
    pub title: &'a str,
    pub urgency: i32,
    pub due_at: Option<DateTime<Utc>>,
}

pub(crate) async fn notify_account(
    tx: &mut Transaction<'_, Postgres>,
    n: NotifyAccount<'_>,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO desk_todo (object_type, object_id, node_key, round_no, account_id, title, urgency, due_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (object_type, object_id, node_key, round_no, account_id) DO NOTHING",
    )
    .bind(n.object_type)
    .bind(n.object_id)
    .bind(n.node_key)
    .bind(n.round_no)
    .bind(n.account_id)
    .bind(n.title)
    .bind(n.urgency)
    .bind(n.due_at)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// P1 提交即通知值班与主管；投诉事件同步升级主管。
pub(crate) async fn notify_ticket_escalation(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
    group_id: Option<Uuid>,
    priority: &str,
    complaint: bool,
    title: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if priority != "P1" && !complaint {
        return Ok(());
    }
    if let Some(gid) = group_id {
        let lead: Option<Uuid> = sqlx::query_scalar("SELECT lead_id FROM svc_group WHERE id = $1")
            .bind(gid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
        if let Some(emp) = lead
            && let Some(acc) = account_for_employee(tx, emp).await?
        {
            notify_account(
                tx,
                NotifyAccount {
                    object_type: "svc_ticket",
                    object_id: ticket_id,
                    node_key: if complaint {
                        "svc_complaint_escalate"
                    } else {
                        "svc_p1_notify"
                    },
                    round_no: 1,
                    account_id: acc,
                    title: &format!("工单升级：{title}"),
                    urgency: if complaint { 3 } else { 2 },
                    due_at: Some(now),
                },
            )
            .await?;
        }
        let duty: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT a.id FROM svc_shift s JOIN iam_account a ON a.employee_id = s.employee_id AND a.realm = 'staff' AND a.state = 'active' WHERE s.group_id = $1 AND s.starts_at <= $2 AND s.ends_at > $2",
        )
        .bind(gid)
        .bind(now)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        for acc in duty {
            notify_account(
                tx,
                NotifyAccount {
                    object_type: "svc_ticket",
                    object_id: ticket_id,
                    node_key: if complaint {
                        "svc_complaint_duty"
                    } else {
                        "svc_p1_duty"
                    },
                    round_no: 1,
                    account_id: acc,
                    title: &format!("值班主任提醒：{title}"),
                    urgency: if complaint { 3 } else { 2 },
                    due_at: Some(now),
                },
            )
            .await?;
        }
    }
    Ok(())
}

/// 门户成员/站点准入校验（客户会话）。
pub(crate) async fn portal_member_ok(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    code: &str,
) -> AppResult<(Uuid, Uuid)> {
    if ctx.principal.realm != Realm::Customer {
        return Err(ApiError::new(403, code, "仅客户成员可访问"));
    }
    let Some(customer_id) = ctx.principal.customer_id else {
        return Err(ApiError::new(403, code, "缺少客户上下文"));
    };
    let member: Option<(Uuid, String, Option<DateTime<Utc>>, String)> = if let Some(mid) =
        ctx.principal.member_id
    {
        sqlx::query_as(
            "SELECT id, state, ends_at, member_role FROM iam_member WHERE id = $1 AND customer_id = $2 AND account_id = $3",
        )
        .bind(mid)
        .bind(customer_id)
        .bind(ctx.principal.account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        sqlx::query_as(
            "SELECT id, state, ends_at, member_role FROM iam_member WHERE account_id = $1 AND customer_id = $2 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(ctx.principal.account_id)
        .bind(customer_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    };
    let Some((member_id, state, ends_at, role)) = member else {
        return Err(ApiError::new(403, code, "非有效客户成员"));
    };
    if state != "active" || ends_at.is_some_and(|e| e <= ctx.now) {
        return Err(ApiError::new(403, code, "客户成员未生效或已到期"));
    }
    if let Some(site_id) = ctx.principal.site_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM iam_member_site WHERE member_id = $1 AND site_id = $2 AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3))",
        )
        .bind(member_id)
        .bind(site_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !ok {
            return Err(ApiError::new(403, code, "当前站点未授权"));
        }
    }
    let _ = role;
    Ok((member_id, customer_id))
}

pub(crate) async fn member_is_admin(
    tx: &mut Transaction<'_, Postgres>,
    member_id: Uuid,
) -> AppResult<bool> {
    let role: Option<String> =
        sqlx::query_scalar("SELECT member_role FROM iam_member WHERE id = $1")
            .bind(member_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    Ok(role.as_deref() == Some("admin"))
}

/// 门户披露 scope：本人工单、企业管理员、或合同披露含 tickets/service/ticket/all。
pub(crate) async fn portal_ticket_visible(
    tx: &mut Transaction<'_, Postgres>,
    member_id: Uuid,
    account_id: Uuid,
    ticket_id: Uuid,
    submitter_id: Uuid,
) -> AppResult<bool> {
    if submitter_id == account_id {
        return Ok(true);
    }
    if member_is_admin(tx, member_id).await? {
        return Ok(true);
    }
    let scopes: Vec<Value> = sqlx::query_scalar(
        "SELECT d.scope FROM ct_disclosure d JOIN ct_version v ON v.id = d.version_id JOIN ct_contract c ON c.id = v.contract_id JOIN svc_scope s ON s.contract_id = c.id WHERE d.member_id = $1 AND d.revoked_at IS NULL AND s.ticket_id = $2 AND s.result = 'covered'",
    )
    .bind(member_id)
    .bind(ticket_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    for scope in scopes {
        if let Some(arr) = scope.as_array()
            && arr.iter().any(|v| {
                matches!(
                    v.as_str(),
                    Some("tickets") | Some("ticket") | Some("service") | Some("all")
                )
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) async fn insert_attachments(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    message_id: Option<Uuid>,
    file_ids: Option<&Vec<Uuid>>,
    visible: bool,
    code: &str,
) -> AppResult<()> {
    let Some(ids) = file_ids else {
        return Ok(());
    };
    for fid in ids {
        let row: Option<(Option<Uuid>, String)> =
            sqlx::query_as("SELECT owner_id, status FROM sys_file WHERE id = $1")
                .bind(fid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
        let Some((owner, status)) = row else {
            return Err(ApiError::state_conflict(code, "附件不存在"));
        };
        if owner != Some(ctx.principal.account_id) {
            return Err(ApiError::state_conflict(code, "附件不属于当前会话"));
        }
        if !matches!(status.as_str(), "pending" | "ready") {
            return Err(ApiError::state_conflict(code, "附件状态不可用"));
        }
        sqlx::query(
            "INSERT INTO svc_attachment (ticket_id, message_id, file_id, uploaded_by, visible) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (ticket_id, file_id) DO NOTHING",
        )
        .bind(ticket_id)
        .bind(message_id)
        .bind(fid)
        .bind(ctx.principal.account_id)
        .bind(visible)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(())
}

pub(crate) async fn next_seq(
    tx: &mut Transaction<'_, Postgres>,
    table: &str,
    ticket_id: Uuid,
) -> AppResult<i32> {
    let sql = format!("SELECT COALESCE(MAX(seq), 0) + 1 FROM {table} WHERE ticket_id = $1");
    let seq: i32 = sqlx::query_scalar(&sql)
        .bind(ticket_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    Ok(seq)
}

pub(crate) struct TransitionLog<'a> {
    pub old_status: Option<&'a str>,
    pub new_status: &'a str,
    pub old_priority: Option<&'a str>,
    pub priority: &'a str,
    pub reason: &'a str,
    pub approval_id: Option<Uuid>,
}

/// 写入状态/优先级轨迹（history_id 关联同事务审计事件）。
pub(crate) async fn write_transition(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    log: TransitionLog<'_>,
) -> AppResult<Uuid> {
    let TransitionLog {
        old_status,
        new_status,
        old_priority,
        priority,
        reason,
        approval_id,
    } = log;
    let audit_id = hope_iam::write_audit(
        tx,
        ctx,
        "svc_ticket.transition",
        "svc_ticket",
        Some(ticket_id),
        Some(json!({"status": old_status, "priority": old_priority})),
        Some(json!({
            "status": new_status,
            "priority": priority,
            "reason": crate::redact_text(reason),
            "approval_id": approval_id,
        })),
    )
    .await?;
    let seq = next_seq(tx, "svc_transition", ticket_id).await?;
    sqlx::query(
        "INSERT INTO svc_transition (ticket_id, seq, actor_id, old_status, new_status, old_priority, priority, reason, happened_at, approval_id, history_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
    )
    .bind(ticket_id)
    .bind(seq)
    .bind(ctx.principal.account_id)
    .bind(old_status)
    .bind(new_status)
    .bind(old_priority)
    .bind(priority)
    .bind(crate::redact_text(reason))
    .bind(ctx.now)
    .bind(approval_id)
    .bind(audit_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(audit_id)
}

/// 创建工单双钟（首次提交即计时）。
pub(crate) async fn open_clocks(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    customer_id: Uuid,
    priority: &str,
    submitted_at: DateTime<Utc>,
) -> AppResult<ClockSnapshot> {
    let contract_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM ct_contract WHERE customer_id = $1 AND legal_state = 'active' ORDER BY effective_at DESC NULLS LAST, created_at DESC LIMIT 1",
    )
    .bind(customer_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let snap = sla::resolve_sla(tx, contract_id, priority, ctx.now).await?;
    let rule_id = sla::standard_rule_id(tx, priority).await?;
    for clock_type in ["reply", "resolve"] {
        let (warn_at, due_at) = compute_warn_due(&snap, clock_type, submitted_at, 0);
        sqlx::query(
            "INSERT INTO svc_clock (ticket_id, round_no, clock_type, revision, rule_id, calendar_snapshot, started_at, spent_seconds, warn_at, due_at, status) VALUES ($1,1,$2,1,$3,$4,$5,0,$6,$7,'running')",
        )
        .bind(ticket_id)
        .bind(clock_type)
        .bind(rule_id)
        .bind(snap.to_json())
        .bind(submitted_at)
        .bind(warn_at)
        .bind(due_at)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    Ok(snap)
}

pub(crate) async fn ticket_row(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> AppResult<TicketRow> {
    sqlx::query_as::<_, TicketRow>(
        "SELECT id, ticket_no, customer_id, contact_id, submitter_id, agent_id, site_id, channel, source_ref, category_id, title, details, urgency, priority, group_id, owner_id, submitted_at, accepted_at, feedback_at, status, row_version FROM svc_ticket WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(ApiError::not_found)
}

#[derive(Debug, sqlx::FromRow)]
pub struct TicketRow {
    pub id: Uuid,
    pub ticket_no: String,
    pub customer_id: Uuid,
    pub contact_id: Option<Uuid>,
    pub submitter_id: Uuid,
    pub agent_id: Option<Uuid>,
    pub site_id: Option<Uuid>,
    pub channel: String,
    pub source_ref: Option<String>,
    pub category_id: Uuid,
    pub title: String,
    pub details: String,
    pub urgency: String,
    pub priority: String,
    pub group_id: Option<Uuid>,
    pub owner_id: Option<Uuid>,
    pub submitted_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub feedback_at: Option<DateTime<Utc>>,
    pub status: String,
    pub row_version: i64,
}

pub(crate) async fn create_ticket_impl(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    body: TicketInput,
    portal: bool,
) -> AppResult<Value> {
    let title = text_field("title", &body.title, 1, 200)?;
    let details = text_field("details", &body.details, 1, 8000)?;
    let urgency = text_field("urgency", &body.urgency, 1, 16)?;
    let impact = body
        .impact
        .as_deref()
        .map(|v| text_field("impact", v, 0, 500))
        .transpose()?;
    let reproduce = body
        .reproduce
        .as_deref()
        .map(|v| text_field("reproduce", v, 0, 2000))
        .transpose()?;
    let error_text = body
        .error_text
        .as_deref()
        .map(|v| text_field("error_text", v, 0, 2000))
        .transpose()?;
    let expected = body
        .expected
        .as_deref()
        .map(|v| text_field("expected", v, 0, 500))
        .transpose()?;
    let code = if portal {
        "05_001_CATEGORY_OFF"
    } else {
        "05_002_IDENTITY_UNVERIFIED"
    };
    let fail = |msg: &str| -> ApiError {
        if portal {
            ApiError::state_conflict(code, msg)
        } else {
            ApiError::new(409, code, msg)
        }
    };
    let cat: Option<(bool, Option<Uuid>, bool)> =
        sqlx::query_as("SELECT active, group_id, complaint FROM svc_category WHERE id = $1")
            .bind(body.category_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((active, group_id, complaint)) = cat else {
        return Err(fail("工单分类不存在"));
    };
    if !active {
        return Err(fail("工单分类已停用"));
    }
    let (customer_id, contact_id, agent_id, channel, source_ref) = if portal {
        let (_, customer_id) = portal_member_ok(tx, ctx, "05_001_CATEGORY_OFF").await?;
        let contact: Option<Uuid> = sqlx::query_scalar(
            "SELECT contact_id FROM iam_member WHERE account_id = $1 AND customer_id = $2 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(ctx.principal.account_id)
        .bind(customer_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
        .flatten();
        (customer_id, contact, None, "portal".to_string(), None)
    } else {
        let emp = actor_emp(ctx)?;
        let customer_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_customer WHERE id = $1 AND deleted_at IS NULL)",
        )
        .bind(body.customer_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !customer_ok {
            return Err(ApiError::new(
                409,
                "05_002_IDENTITY_UNVERIFIED",
                "客户不存在",
            ));
        }
        let contact_id = body.contact_id.ok_or_else(|| {
            ApiError::new(
                409,
                "05_002_IDENTITY_UNVERIFIED",
                "代录必须指定已核身联系人",
            )
        })?;
        let linked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM crm_customer_contact WHERE customer_id = $1 AND contact_id = $2 AND employment <> 'left')",
        )
        .bind(body.customer_id)
        .bind(contact_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if !linked {
            return Err(ApiError::new(
                409,
                "05_002_IDENTITY_UNVERIFIED",
                "联系人不属于该客户或已离职",
            ));
        }
        let channel = text_field("channel", &body.channel.clone().unwrap_or_default(), 1, 24)?;
        let source_ref = text_field("source_ref", source_ref_or_empty(&body.source_ref), 1, 120)?;
        let cl = channel.to_ascii_lowercase();
        let is_consult = [
            "ai",
            "chat",
            "consult",
            "agent",
            "智能客服",
            "转人工",
            "在线咨询",
        ]
        .iter()
        .any(|k| cl == *k || cl.contains(k));
        if is_consult {
            let (chat_ok, inquiry_ok) = if let Ok(sid) = Uuid::parse_str(source_ref.trim()) {
                let chat: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM cms_chat c JOIN iam_member m ON m.id = c.member_id WHERE c.id = $1 AND m.customer_id = $2 AND m.state = 'active')",
                )
                .bind(sid)
                .bind(body.customer_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                let inquiry: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM crm_inquiry WHERE id = $1 AND customer_id = $2 AND result IN ('created', 'appended'))",
                )
                .bind(sid)
                .bind(body.customer_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(ApiError::internal)?;
                (chat, inquiry)
            } else {
                (false, false)
            };
            if !chat_ok && !inquiry_ok {
                return Err(ApiError::new(
                    409,
                    "05_002_IDENTITY_UNVERIFIED",
                    "咨询转工单须客户明确确认且仅传必要摘要，匿名咨询不得直接开单",
                ));
            }
        }
        (
            body.customer_id,
            Some(contact_id),
            Some(emp),
            channel,
            Some(source_ref),
        )
    };
    let ticket_id = Uuid::now_v7();
    let no = ticket_no(ctx.now);
    let priority = state::priority_from_urgency(&urgency).to_string();
    let request_key = format!("tk-{}", Uuid::new_v4().simple());
    sqlx::query(
        "INSERT INTO svc_ticket (id, ticket_no, request_key, customer_id, contact_id, submitter_id, agent_id, site_id, channel, source_ref, category_id, title, details, occurred_at, impact, reproduce, error_text, expected, urgency, priority, group_id, status, submitted_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,'new',$22)",
    )
    .bind(ticket_id)
    .bind(&no)
    .bind(&request_key)
    .bind(customer_id)
    .bind(contact_id)
    .bind(ctx.principal.account_id)
    .bind(agent_id)
    .bind(if portal { ctx.principal.site_id } else { None })
    .bind(&channel)
    .bind(&source_ref)
    .bind(body.category_id)
    .bind(&title)
    .bind(&details)
    .bind(body.occurred_at)
    .bind(&impact)
    .bind(&reproduce)
    .bind(&error_text)
    .bind(&expected)
    .bind(&urgency)
    .bind(&priority)
    .bind(group_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_transition(
        tx,
        ctx,
        ticket_id,
        TransitionLog {
            old_status: None,
            new_status: "new",
            old_priority: None,
            priority: &priority,
            reason: "提交工单",
            approval_id: None,
        },
    )
    .await?;
    open_clocks(tx, ctx, ticket_id, customer_id, &priority, ctx.now).await?;
    insert_attachments(
        tx,
        ctx,
        ticket_id,
        None,
        body.file_ids.as_ref(),
        portal,
        if portal {
            "05_001_FILE_SCOPE"
        } else {
            "05_002_FILE_SCOPE"
        },
    )
    .await?;
    notify_ticket_escalation(
        tx, ticket_id, group_id, &priority, complaint, &title, ctx.now,
    )
    .await?;
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_ticket.create",
        "svc_ticket",
        Some(ticket_id),
        None,
        Some(crate::redacted_value(&json!({
            "ticket_no": no,
            "title": title,
            "category_id": body.category_id,
            "priority": priority,
            "portal": portal,
            "source_ref": source_ref,
        }))),
    )
    .await?;
    Ok(json!({"id": ticket_id, "ticket_no": no, "submitted_at": ctx.now}))
}

fn source_ref_or_empty(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or("")
}

pub struct TicketInput {
    pub customer_id: Uuid,
    pub contact_id: Option<Uuid>,
    pub channel: Option<String>,
    pub source_ref: Option<String>,
    pub category_id: Uuid,
    pub title: String,
    pub details: String,
    pub occurred_at: Option<DateTime<Utc>>,
    pub impact: Option<String>,
    pub reproduce: Option<String>,
    pub error_text: Option<String>,
    pub expected: Option<String>,
    pub urgency: String,
    pub file_ids: Option<Vec<Uuid>>,
}

pub async fn create_portal_ticket(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    b: CreatePortalTicket,
) -> AppResult<Value> {
    create_ticket_impl(
        tx,
        ctx,
        TicketInput {
            customer_id: Uuid::nil(),
            contact_id: None,
            channel: None,
            source_ref: None,
            category_id: b.category_id,
            title: b.title,
            details: b.details,
            occurred_at: b.occurred_at,
            impact: b.impact,
            reproduce: b.reproduce,
            error_text: b.error_text,
            expected: b.expected,
            urgency: b.urgency,
            file_ids: b.file_ids,
        },
        true,
    )
    .await
}

pub async fn create_staff_ticket(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    b: CreateStaffTicket,
) -> AppResult<Value> {
    create_ticket_impl(
        tx,
        ctx,
        TicketInput {
            customer_id: b.customer_id,
            contact_id: Some(b.contact_id),
            channel: Some(b.channel),
            source_ref: Some(b.source_ref),
            category_id: b.category_id,
            title: b.title,
            details: b.details,
            occurred_at: None,
            impact: None,
            reproduce: None,
            error_text: None,
            expected: None,
            urgency: b.urgency,
            file_ids: None,
        },
        false,
    )
    .await
}

const PORTAL_MSG_ERR: &str = "05_005_TICKET_SCOPE";

pub(crate) async fn portal_ticket_for_customer(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    code: &str,
) -> AppResult<(TicketRow, Uuid)> {
    let (member_id, customer_id) = portal_member_ok(tx, ctx, code).await?;
    let t = ticket_row(tx, ticket_id).await?;
    if t.customer_id != customer_id {
        return Err(ApiError::state_conflict(code, "工单不属于当前企业"));
    }
    if let Some(site_id) = t.site_id {
        let admitted = ctx.principal.site_id == Some(site_id)
            || (ctx.principal.site_id.is_none()
                && (ctx.principal.allowed_site_ids.contains(&site_id)
                    || ctx.principal.allowed_site_ids.is_empty()));
        if !admitted {
            return Err(ApiError::state_conflict(code, "工单站点未授权"));
        }
    }
    if !portal_ticket_visible(
        tx,
        member_id,
        ctx.principal.account_id,
        ticket_id,
        t.submitter_id,
    )
    .await?
    {
        return Err(ApiError::state_conflict(code, "未获该工单披露授权"));
    }
    Ok((t, member_id))
}

/// API-05-005 客户补充留言（supplement 在 input 状态恢复处理并恢复计时）。
pub async fn portal_message(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: PortalMessageReq,
) -> AppResult<Value> {
    let (t, _) = portal_ticket_for_customer(tx, ctx, ticket_id, PORTAL_MSG_ERR).await?;
    check_version(if_match, t.row_version, "05_005_TICKET_CLOSED")?;
    let kind = text_field("kind", &b.kind, 1, 16)?;
    if !matches!(kind.as_str(), "supplement" | "urge") {
        return Err(ApiError::invalid_field("kind", "仅支持 supplement 或 urge"));
    }
    let body_text = text_field("body", &b.body, 1, 4000)?;
    if t.status == "cancelled" || t.status == "closed" {
        return Err(ApiError::new(
            409,
            "05_005_TICKET_CLOSED",
            "当前状态不可留言",
        ));
    }
    if kind == "urge" {
        let recent: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM svc_message WHERE ticket_id = $1 AND kind = 'urge' AND author_id = $2 AND sent_at > $3)",
        )
        .bind(ticket_id)
        .bind(ctx.principal.account_id)
        .bind(ctx.now - chrono::Duration::hours(24))
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        if recent {
            return Err(ApiError::new(
                422,
                "05_005_URGE_LIMIT",
                "24 小时内催办次数已达上限",
            ));
        }
    }
    let seq = next_seq(tx, "svc_message", ticket_id).await?;
    let message_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_message (id, ticket_id, seq, author_id, kind, visibility, body, valid_reply, sent_at) VALUES ($1,$2,$3,$4,$5,'public',$6,false,$7)",
    )
    .bind(message_id)
    .bind(ticket_id)
    .bind(seq)
    .bind(ctx.principal.account_id)
    .bind(&kind)
    .bind(&body_text)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    insert_attachments(
        tx,
        ctx,
        ticket_id,
        Some(message_id),
        b.file_ids.as_ref(),
        true,
        "05_005_FILE_SCOPE",
    )
    .await?;
    let mut status = t.status.clone();
    if status == "input" && kind == "supplement" {
        // SM0505-1-A04 客户回复恢复处理；解除解决时钟暂停并续计
        status = "working".to_string();
        write_transition(
            tx,
            ctx,
            ticket_id,
            TransitionLog {
                old_status: Some("input"),
                new_status: "working",
                old_priority: Some(&t.priority),
                priority: &t.priority,
                reason: "客户补充材料",
                approval_id: None,
            },
        )
        .await?;
        resume_resolve_clock(tx, ticket_id, ctx.now).await?;
        sqlx::query(
            "UPDATE svc_ticket SET status = 'working', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(ticket_id)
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
    Ok(json!({"message_id": message_id, "status": status}))
}

async fn resume_resolve_clock(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let clock: Option<(Uuid, String, Value, DateTime<Utc>, i64, i32)> = sqlx::query_as(
        "SELECT id, status, calendar_snapshot, started_at, spent_seconds, round_no FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'resolve' ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((clock_id, status, snap_val, started_at, spent, _round)) = clock else {
        return Ok(());
    };
    if status != "paused" {
        return Ok(());
    }
    let snap = ClockSnapshot::from_json(&snap_val)?;
    // 统一时间账户：paused 区段不计入已耗；暂停区段秒数单列到 svc_pause.excluded_seconds
    let account = reanchor_clock(&snap, "resolve", &status, started_at, spent, now);
    let excluded = excluded_seconds(&snap.calendar, &status, started_at, now);
    let pause: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM svc_pause WHERE clock_id = $1 AND ends_at IS NULL ORDER BY starts_at DESC LIMIT 1",
    )
    .bind(clock_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some((pid,)) = pause {
        sqlx::query(
            "UPDATE svc_pause SET ends_at = $2, excluded_seconds = $3, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(pid)
        .bind(now)
        .bind(excluded)
        .execute(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    }
    sqlx::query(
        "UPDATE svc_clock SET status = 'running', started_at = $2, spent_seconds = $3, warn_at = $4, due_at = $5, updated_at = $2, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(clock_id)
    .bind(now)
    .bind(account.spent_seconds)
    .bind(account.warn_at)
    .bind(account.due_at)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// 核实工单权益（API-05-006）：合同/项目有效权益扣次、余额不足拒绝并审计、争议不自动通过。
pub async fn verify_scope(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: ScopeReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_006_RIGHT_SCOPE")?;
    let reason = reason_field(&b.reason, "05_006_RIGHT_SCOPE")?;
    let cat_group: Option<Uuid> =
        sqlx::query_scalar("SELECT group_id FROM svc_category WHERE id = $1")
            .bind(t.category_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
            .flatten();
    ensure_supervisor(tx, ctx, t.group_id.or(cat_group), "05_006_RIGHT_SCOPE").await?;

    let existing: Option<(Uuid, String, i32, Option<Uuid>, Value)> = sqlx::query_as(
        "SELECT id, result, revision, contract_id, basis FROM svc_scope WHERE ticket_id = $1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if let Some((sid, result, _rev, _cid, basis)) = &existing
        && result == "covered"
    {
        let avail = basis
            .get("available_after")
            .map(|v| v.to_string().trim_matches('"').to_string())
            .unwrap_or_else(|| "0".to_string());
        return Ok(json!({"scope_id": sid, "result": "covered", "available": avail}));
    }

    let contract_id = match b.contract_id {
        Some(cid) => Some(cid),
        None => {
            sqlx::query_scalar(
                "SELECT id FROM ct_contract WHERE customer_id = $1 AND legal_state IN ('active','terminated') ORDER BY effective_at DESC NULLS LAST, created_at DESC LIMIT 1",
            )
            .bind(t.customer_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?
        }
    };
    let Some(contract_id) = contract_id else {
        return Err(ApiError::new(
            409,
            "05_006_RIGHT_SCOPE",
            "客户无有效服务合同",
        ));
    };
    type ContractRow = (Uuid, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>);
    let contract: Option<ContractRow> = sqlx::query_as(
        "SELECT customer_id, legal_state, effective_at, ended_at FROM ct_contract WHERE id = $1",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((c_customer, legal_state, effective_at, ended_at)) = contract else {
        return Err(ApiError::new(409, "05_006_RIGHT_SCOPE", "服务合同不存在"));
    };
    if c_customer != t.customer_id {
        return Err(ApiError::new(409, "05_006_RIGHT_SCOPE", "合同不属于该客户"));
    }
    let version_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM ct_version WHERE contract_id = $1 AND state = 'active' ORDER BY revision DESC LIMIT 1",
    )
    .bind(contract_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(version_id) = version_id else {
        return Err(ApiError::new(409, "05_006_RIGHT_SCOPE", "合同无生效版本"));
    };
    // 期限以首次提交时点判断；期限内受理后合同到期不自动转收费。
    let period_ok = matches!(legal_state.as_str(), "active" | "terminated")
        && effective_at.is_some_and(|e| e <= t.submitted_at)
        && ended_at.is_none_or(|e| t.submitted_at < e);
    let line_row: Option<(Uuid, Option<Uuid>, String, String, Value, String)> = if let Some(rid) =
        b.right_id
    {
        sqlx::query_as(
            "SELECT l.id, l.product_id, l.unit, l.title, l.work_scope, l.qty::text FROM ct_line l WHERE l.id = $1 AND l.version_id = $2",
        )
        .bind(rid)
        .bind(version_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        let lines: Vec<(Uuid, Option<Uuid>, String, String, Value, String)> = sqlx::query_as(
            "SELECT l.id, l.product_id, l.unit, l.title, l.work_scope, l.qty::text FROM ct_line l WHERE l.version_id = $1 ORDER BY l.line_no",
        )
        .bind(version_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
        lines.into_iter().find(|(_, _, _, _, ws, _)| {
            ws.get("category_ids")
                .and_then(|v| v.as_array())
                .is_none_or(|arr| {
                    arr.is_empty()
                        || arr
                            .iter()
                            .any(|x| x.as_str() == Some(&t.category_id.to_string()))
                })
        })
    };
    let rev: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) + 1 FROM svc_scope WHERE ticket_id = $1",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let (result, line_id, product_id, basis, available_text) = if !period_ok {
        (
            "excluded".to_string(),
            line_row.as_ref().map(|r| r.0),
            line_row.as_ref().and_then(|r| r.1),
            json!({
                "reason_code": "OUT_OF_PERIOD",
                "submitted_at": t.submitted_at,
                "contract_id": contract_id,
                "line_id": line_row.as_ref().map(|r| r.0),
                "deducted": false,
                "customer_id": t.customer_id,
            }),
            "0".to_string(),
        )
    } else if line_row.is_none() {
        (
            "excluded".to_string(),
            None,
            None,
            json!({
                "reason_code": "NO_MATCHING_LINE",
                "contract_id": contract_id,
                "version_id": version_id,
                "deducted": false,
            }),
            "0".to_string(),
        )
    } else {
        let (line_id, product_id, _unit_orig, _title, ws, qty_text) = line_row.unwrap();
        let quota: i64 = ws
            .get("quota")
            .or_else(|| ws.get("service_units"))
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
            .unwrap_or_else(|| qty_text.parse::<f64>().map(|f| f as i64).unwrap_or(1))
            .max(0);
        let unit = ws
            .get("unit")
            .and_then(|v| v.as_str())
            .unwrap_or("count")
            .to_string();
        let asset_required = ws
            .get("asset_required")
            .or_else(|| ws.get("need_asset"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let service_until = ws.get("service_until").and_then(|v| v.as_str());
        let line_period_ok = service_until.is_none_or(|s| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()
                .is_some_and(|d| (t.submitted_at + chrono::Duration::hours(8)).date_naive() <= d)
        });
        if !line_period_ok {
            (
                "excluded".to_string(),
                Some(line_id),
                product_id,
                json!({
                    "reason_code": "LINE_OUT_OF_PERIOD",
                    "contract_id": contract_id,
                    "line_id": line_id,
                    "service_until": service_until,
                    "deducted": false,
                }),
                "0".to_string(),
            )
        } else if asset_required && b.asset_id.is_none() {
            (
                "disputed".to_string(),
                Some(line_id),
                product_id,
                json!({
                    "reason_code": "ASSET_REQUIRED_MISSING",
                    "contract_id": contract_id,
                    "line_id": line_id,
                    "product_id": product_id,
                    "right_id": line_id,
                    "unit": unit,
                    "quota": quota,
                    "deducted": false,
                    "owner": "服务主管/销售人工核实",
                    "instruction": "转人工核实，不自动通过也不静默拒绝",
                }),
                "0".to_string(),
            )
        } else {
            let used: i64 = sqlx::query_scalar(
                "SELECT COUNT(DISTINCT s.ticket_id) FROM svc_scope s JOIN svc_ticket st ON st.id = s.ticket_id WHERE s.right_id = $1 AND s.result = 'covered' AND st.status <> 'cancelled' AND st.id <> $2",
            )
            .bind(line_id)
            .bind(ticket_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
            if used >= quota {
                // 余额不足拒绝；拒绝审计由 API 层 record_rejection 记录（含错误码/对象/主体/客户范围）。
                return Err(ApiError::new(
                    409,
                    "05_006_RIGHT_SCOPE",
                    format!("权益余额不足（额度 {quota}，已用 {used}，剩余 0），拒绝不经合同扣次"),
                ));
            }
            let before = quota - used;
            let after = before - 1;
            (
                "covered".to_string(),
                Some(line_id),
                product_id,
                json!({
                    "contract_id": contract_id,
                    "version_id": version_id,
                    "line_id": line_id,
                    "right_id": line_id,
                    "unit": unit,
                    "quota": quota,
                    "used_before": used,
                    "available_before": before,
                    "available_after": after,
                    "deducted": true,
                    "deduct_units": 1,
                    "period_ok": period_ok,
                    "submitted_at": t.submitted_at,
                    "asset_required": asset_required,
                    "asset_id": b.asset_id,
                    "env_id": b.env_id,
                    "note": "A口径：right_id 记 ct_line.id；扣次流水随 svc_scope.basis 与审计可追溯",
                }),
                after.to_string(),
            )
        }
    };
    let scope_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_scope (id, ticket_id, revision, product_id, asset_id, env_id, contract_id, right_id, checked_by, result, basis, reason) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(scope_id)
    .bind(ticket_id)
    .bind(rev)
    .bind(product_id)
    .bind(b.asset_id)
    .bind(b.env_id)
    .bind(if period_ok { Some(contract_id) } else { None })
    .bind(line_id)
    .bind(emp)
    .bind(&result)
    .bind(&basis)
    .bind(&reason)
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
        "svc_scope.verify",
        "svc_scope",
        Some(scope_id),
        None,
        Some(crate::redacted_value(&json!({
            "ticket_id": ticket_id,
            "result": result,
            "basis": basis,
            "reason": reason,
        }))),
    )
    .await?;
    Ok(json!({
        "scope_id": scope_id,
        "result": result,
        "available": if result == "covered" { available_text } else { "0".to_string() },
    }))
}

/// 派单及转派（API-05-007）。
pub async fn assign(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: AssignReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_007_SHIFT_UNAVAILABLE")?;
    let reason = reason_field(&b.reason, "05_007_SHIFT_UNAVAILABLE")?;
    if !matches!(t.status.as_str(), "queued" | "working" | "input") {
        return Err(ApiError::state_conflict(
            "05_007_SHIFT_UNAVAILABLE",
            "当前状态不可派单",
        ));
    }
    ensure_supervisor(tx, ctx, Some(b.group_id), "05_007_SHIFT_UNAVAILABLE").await?;
    if !matches!(b.role.as_str(), "primary" | "assistant") {
        return Err(ApiError::invalid_field(
            "role",
            "仅支持 primary 或 assistant",
        ));
    }
    let group: Option<(bool,)> = sqlx::query_as("SELECT active FROM svc_group WHERE id = $1")
        .bind(b.group_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if !group.is_some_and(|g| g.0) {
        return Err(ApiError::state_conflict(
            "05_007_SHIFT_UNAVAILABLE",
            "服务组不可用",
        ));
    }
    let emp_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_employee WHERE id = $1 AND state = 'active')",
    )
    .bind(b.employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if !emp_ok {
        return Err(ApiError::state_conflict(
            "05_007_SHIFT_UNAVAILABLE",
            "接收员工非在职",
        ));
    }
    let shift_cap: Option<i32> = sqlx::query_scalar(
        "SELECT MAX(capacity) FROM svc_shift WHERE group_id = $1 AND employee_id = $2 AND starts_at <= $3 AND ends_at > $3",
    )
    .bind(b.group_id)
    .bind(b.employee_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some(capacity) = shift_cap else {
        return Err(ApiError::state_conflict(
            "05_007_SHIFT_UNAVAILABLE",
            "人员非可用班次",
        ));
    };
    let load: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT a.ticket_id) FROM svc_assignment a JOIN svc_ticket st ON st.id = a.ticket_id WHERE a.employee_id = $1 AND a.status = 'accepted' AND a.role = 'primary' AND st.status IN ('queued','working','input','verify')",
    )
    .bind(b.employee_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    if b.role == "primary" && load >= capacity as i64 {
        return Err(ApiError::new(409, "05_007_WORKLOAD_FULL", "跨组负荷已满"));
    }
    // 原主办：当前有效主办分派或工单 owner
    let prev: Option<Uuid> = sqlx::query_scalar(
        "SELECT employee_id FROM svc_assignment WHERE ticket_id = $1 AND role = 'primary' AND status = 'accepted' LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .or(t.owner_id);
    let assignment_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO svc_assignment (id, ticket_id, group_id, previous_id, employee_id, assigned_by, role, reason, assigned_at, status) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'pending')",
    )
    .bind(assignment_id)
    .bind(ticket_id)
    .bind(b.group_id)
    .bind(prev)
    .bind(b.employee_id)
    .bind(emp)
    .bind(&b.role)
    .bind(&reason)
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
    if let Some(acc) = account_for_employee(tx, b.employee_id).await? {
        notify_account(
            tx,
            NotifyAccount {
                object_type: "svc_ticket",
                object_id: ticket_id,
                node_key: "svc_assignment_pending",
                round_no: 1,
                account_id: acc,
                title: &format!("新工单分派待接收：{}", t.title),
                urgency: 1,
                due_at: None,
            },
        )
        .await?;
    }
    hope_iam::write_audit(
        tx,
        ctx,
        "svc_assignment.assign",
        "svc_assignment",
        Some(assignment_id),
        None,
        Some(json!({"ticket_id": ticket_id, "group_id": b.group_id, "employee_id": b.employee_id, "role": b.role, "reason": reason})),
    )
    .await?;
    Ok(json!({"assignment_id": assignment_id, "previous_id": prev}))
}

/// 登记服务回复（API-05-008）；对客有效回复停止首响钟，内部回复不泄露门户。
pub async fn staff_message(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: StaffMessageReq,
) -> AppResult<Value> {
    let emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_008_MESSAGE_SCOPE")?;
    let visibility = text_field("visibility", &b.visibility, 1, 16)?;
    if !matches!(visibility.as_str(), "public" | "internal") {
        return Err(ApiError::invalid_field(
            "visibility",
            "仅支持 public 或 internal",
        ));
    }
    let body_text = text_field("body", &b.body, 1, 4000)?;
    if !matches!(t.status.as_str(), "working" | "input" | "verify" | "queued") {
        return Err(ApiError::new(422, "05_008_REPLY_SCOPE", "当前状态不可回复"));
    }
    // 主办或协办：owner 或有效分派员工（主管/管理员亦可）
    let is_participant = t.owner_id == Some(emp)
        || sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM svc_assignment WHERE ticket_id = $1 AND employee_id = $2 AND status = 'accepted')",
        )
        .bind(ticket_id)
        .bind(emp)
        .fetch_one(&mut **tx)
        .await
        .map_err(ApiError::internal)?;
    if !is_participant && !is_admin_or_manager(tx, ctx).await? {
        return Err(ApiError::new(
            422,
            "05_008_REPLY_SCOPE",
            "仅主办或协办可回复",
        ));
    }
    let seq = next_seq(tx, "svc_message", ticket_id).await?;
    let message_id = Uuid::now_v7();
    let valid_reply = visibility == "public";
    sqlx::query(
        "INSERT INTO svc_message (id, ticket_id, seq, author_id, kind, visibility, body, valid_reply, sent_at) VALUES ($1,$2,$3,$4,'reply',$5,$6,$7,$8)",
    )
    .bind(message_id)
    .bind(ticket_id)
    .bind(seq)
    .bind(ctx.principal.account_id)
    .bind(&visibility)
    .bind(&body_text)
    .bind(valid_reply)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    insert_attachments(
        tx,
        ctx,
        ticket_id,
        Some(message_id),
        b.file_ids.as_ref(),
        visibility == "public",
        "05_008_REPLY_SCOPE",
    )
    .await?;
    if valid_reply {
        stop_reply_clock(tx, ticket_id, ctx.now, message_id).await?;
    }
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
        "svc_message.create",
        "svc_message",
        Some(message_id),
        None,
        Some(json!({"ticket_id": ticket_id, "visibility": visibility, "valid_reply": valid_reply, "body_len": body_text.chars().count()})),
    )
    .await?;
    Ok(json!({"message_id": message_id, "valid_reply": valid_reply}))
}

pub(crate) async fn stop_reply_clock_pub(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let clock: Option<(Uuid, Value, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT id, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' AND status = 'running' ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((clock_id, snap_val, started_at, spent)) = clock else {
        return Ok(());
    };
    let snap = ClockSnapshot::from_json(&snap_val)?;
    let total = settled_spent_seconds(&snap.calendar, "running", started_at, spent, now);
    sqlx::query(
        "UPDATE svc_clock SET status = 'stopped', spent_seconds = $2, stopped_at = $3, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(clock_id)
    .bind(total)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

async fn stop_reply_clock(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
    now: DateTime<Utc>,
    message_id: Uuid,
) -> AppResult<()> {
    let clock: Option<(Uuid, Value, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT id, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND clock_type = 'reply' AND status = 'running' ORDER BY round_no DESC, revision DESC LIMIT 1 FOR UPDATE",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((clock_id, snap_val, started_at, spent)) = clock else {
        return Ok(());
    };
    let snap = ClockSnapshot::from_json(&snap_val)?;
    let total = settled_spent_seconds(&snap.calendar, "running", started_at, spent, now);
    sqlx::query(
        "UPDATE svc_clock SET status = 'stopped', spent_seconds = $2, stopped_at = $3, reply_id = $4, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(clock_id)
    .bind(total)
    .bind(now)
    .bind(message_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    Ok(())
}

/// API-05-009 调整优先级（首响钟不暂停重置，解决钟按新规则重算；降级须审批）。
pub async fn change_priority(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    ticket_id: Uuid,
    if_match: Option<&str>,
    b: PriorityReq,
) -> AppResult<Value> {
    let _emp = actor_emp(ctx)?;
    let t = ticket_row(tx, ticket_id).await?;
    check_version(if_match, t.row_version, "05_009_DOWNGRADE_DENIED")?;
    let reason = reason_field(&b.reason, "05_009_DOWNGRADE_DENIED")?;
    state::validate_priority(&b.priority)?;
    ensure_supervisor(tx, ctx, t.group_id, "05_009_DOWNGRADE_DENIED").await?;
    if matches!(t.status.as_str(), "closed" | "cancelled") {
        return Err(ApiError::state_conflict(
            "05_009_DOWNGRADE_DENIED",
            "终态不可调整优先级",
        ));
    }
    let rank = |p: &str| -> i32 {
        match p {
            "P1" => 1,
            "P2" => 2,
            "P3" => 3,
            _ => 4,
        }
    };
    let mut approval_id = None;
    if rank(&b.priority) > rank(&t.priority) {
        let target = TargetObject {
            resource: "svc_ticket",
            id: ticket_id,
            customer_id: Some(t.customer_id),
            site_id: t.site_id,
            owner_employee_id: t.owner_id,
            ..Default::default()
        };
        let binding = hope_iam::service::ApprovalBinding {
            resource: "svc_ticket",
            object_id: ticket_id,
            action: "sm0505-1-priority",
            source_version: t.row_version,
            target: Some(target),
        };
        approval_id = Some(
            hope_iam::validate_approval(
                tx,
                ctx.principal,
                b.approval_id,
                &binding,
                "05_009_DOWNGRADE_DENIED",
                ctx.now,
            )
            .await?,
        );
    }
    // 重新解析合同日历/时限；已耗/已用时长保留
    let contract_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT contract_id FROM svc_scope WHERE ticket_id = $1 AND result = 'covered' ORDER BY revision DESC LIMIT 1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(ApiError::internal)?
    .flatten();
    let snap = sla::resolve_sla(tx, contract_id, &b.priority, ctx.now).await?;
    let rule_id = sla::standard_rule_id(tx, &b.priority).await?;
    type PriorityClockRow = (
        Uuid,
        String,
        String,
        Value,
        DateTime<Utc>,
        i64,
        Option<DateTime<Utc>>,
    );
    let clocks: Vec<PriorityClockRow> = sqlx::query_as(
        "SELECT id, clock_type, status, calendar_snapshot, started_at, spent_seconds, due_at FROM svc_clock WHERE ticket_id = $1 AND status IN ('running','paused','verifying') ORDER BY clock_type, round_no DESC, revision DESC",
    )
    .bind(ticket_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    let mut reply_due = None;
    let mut resolve_due = None;
    for (cid, ctype, status, old_snap_val, started_at, spent, old_due) in clocks {
        let old = ClockSnapshot::from_json(&old_snap_val)?;
        let due_at = if sla::is_accruing(&status) {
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
            due_at
        } else {
            // 停表状态冻结到期：仅换规则/日历快照与已耗，保留区段起点和原 warn/due
            let settled = settled_spent_seconds(&old.calendar, &status, started_at, spent, ctx.now);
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
            old_due.unwrap_or(ctx.now)
        };
        if ctype == "reply" {
            reply_due = Some(due_at);
        } else {
            resolve_due = Some(due_at);
        }
    }
    sqlx::query(
        "UPDATE svc_ticket SET priority = $2, updated_at = $3, row_version = row_version + 1 WHERE id = $1",
    )
    .bind(ticket_id)
    .bind(&b.priority)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::internal)?;
    write_transition(
        tx,
        ctx,
        ticket_id,
        TransitionLog {
            old_status: Some(&t.status),
            new_status: &t.status,
            old_priority: Some(&t.priority),
            priority: &b.priority,
            reason: &reason,
            approval_id,
        },
    )
    .await?;
    Ok(json!({"reply_due": reply_due, "resolve_due": resolve_due}))
}
