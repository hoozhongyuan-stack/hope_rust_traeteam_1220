use chrono::{DateTime, Utc};
use hope_core::AppResult;
use hope_db::audit::AuditEvent;
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::service::{
    NotifyAccount, account_for_employee, next_seq, notify_account, stop_reply_clock_pub,
};
use crate::sla::{ClockSnapshot, auto_close_deadline, excluded_seconds, settled_spent_seconds};

/// 自动关闭 Worker：幂等、可重入、失败可重试；置于本批 Worker 主循环。
pub async fn run_ticket_worker(pool: &PgPool, now: DateTime<Utc>) -> AppResult<usize> {
    let mut closed = 0usize;
    closed += auto_close_due(pool, now).await?;
    remind_before_close(pool, now).await?;
    sla_alerts(pool, now).await?;
    Ok(closed)
}

async fn auto_close_due(pool: &PgPool, now: DateTime<Utc>) -> AppResult<usize> {
    let candidates: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT s.id, s.ticket_id FROM svc_solution s JOIN svc_ticket t ON t.id = s.ticket_id WHERE s.close_due IS NOT NULL AND s.close_due <= $1 AND s.response IS NULL AND s.close_type IS NULL AND s.closed_at IS NULL AND t.status = 'verify' ORDER BY s.close_due LIMIT 100",
    )
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(hope_core::ApiError::internal)?;
    let mut closed = 0usize;
    for (sid, tid) in candidates {
        let mut tx = pool.begin().await.map_err(hope_core::ApiError::internal)?;
        let locked: Option<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM svc_solution WHERE id = $1 AND ticket_id = $2 AND response IS NULL AND close_type IS NULL AND closed_at IS NULL AND close_due <= $3 FOR UPDATE SKIP LOCKED",
        )
        .bind(sid)
        .bind(tid)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        if locked.is_none() {
            tx.rollback().await.ok();
            continue;
        }
        if !eligible_auto_close(&mut tx, tid).await? {
            tx.rollback().await.ok();
            continue;
        }
        let t_locked: Option<(String, String, i64)> = sqlx::query_as(
            "SELECT status, priority, row_version FROM svc_ticket WHERE id = $1 FOR UPDATE",
        )
        .bind(tid)
        .fetch_optional(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        let Some((status, priority, rv)) = t_locked else {
            tx.rollback().await.ok();
            continue;
        };
        if status != "verify" {
            tx.rollback().await.ok();
            continue;
        }
        // 停止解决钟（verifying）与首响钟（若仍在计时）；统一时间账户：停表状态不再累计
        let clocks: Vec<(Uuid, String, Value, DateTime<Utc>, i64)> = sqlx::query_as(
            "SELECT id, status, calendar_snapshot, started_at, spent_seconds FROM svc_clock WHERE ticket_id = $1 AND status IN ('running','paused','verifying') FOR UPDATE",
        )
        .bind(tid)
        .fetch_all(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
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
            .execute(&mut *tx)
            .await
            .map_err(hope_core::ApiError::internal)?;
            sqlx::query(
                "UPDATE svc_pause SET ends_at = $2, excluded_seconds = $3, updated_at = $2, row_version = row_version + 1 WHERE clock_id = $1 AND ends_at IS NULL",
            )
            .bind(cid)
            .bind(now)
            .bind(excluded)
            .execute(&mut *tx)
            .await
            .map_err(hope_core::ApiError::internal)?;
        }
        stop_reply_clock_pub(&mut tx, tid, now).await?;
        sqlx::query(
            "UPDATE svc_solution SET closed_at = $2, close_type = 'automatic', close_reason = '逾期未反馈自动关闭', updated_at = $2, row_version = row_version + 1 WHERE id = $1",
        )
        .bind(sid)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        let audit = AuditEvent::allow(
            "worker:svc_auto_close",
            "system:worker",
            "svc_ticket.auto_close",
            "svc_ticket",
            Some(tid),
            Some(
                json!({"old_status": status, "new_status": "closed", "solution_id": sid, "priority": priority}),
            ),
            now,
        );
        let audit_id = hope_db::audit::write_tx(&mut tx, &audit)
            .await
            .map_err(hope_core::ApiError::internal)?;
        let seq = next_seq(&mut tx, "svc_transition", tid).await?;
        sqlx::query(
            "INSERT INTO svc_transition (ticket_id, seq, actor_id, old_status, new_status, old_priority, priority, reason, happened_at, history_id) VALUES ($1,$2,NULL,$3,'closed',$4,$4,'逾期未反馈自动关闭',$5,$6)",
        )
        .bind(tid)
        .bind(seq)
        .bind(&status)
        .bind(&priority)
        .bind(now)
        .bind(audit_id)
        .execute(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        sqlx::query(
            "UPDATE svc_ticket SET status = 'closed', updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND row_version = $3",
        )
        .bind(tid)
        .bind(now)
        .bind(rv)
        .execute(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        tx.commit().await.map_err(hope_core::ApiError::internal)?;
        closed += 1;
    }
    Ok(closed)
}

async fn eligible_auto_close(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: Uuid,
) -> AppResult<bool> {
    let row: Option<(String, bool)> = sqlx::query_as(
        "SELECT t.priority, c.complaint FROM svc_ticket t JOIN svc_category c ON c.id = t.category_id WHERE t.id = $1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(hope_core::ApiError::internal)?;
    let Some((priority, complaint)) = row else {
        return Ok(false);
    };
    if priority == "P1" || complaint {
        return Ok(false);
    }
    let disputed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM svc_scope s WHERE s.ticket_id = $1 AND s.result = 'disputed' AND s.revision = (SELECT MAX(revision) FROM svc_scope WHERE ticket_id = $1))",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(hope_core::ApiError::internal)?;
    if disputed {
        return Ok(false);
    }
    let open_charge: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM svc_charge WHERE ticket_id = $1 AND status IN ('pending','offered','accepted'))",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(hope_core::ApiError::internal)?;
    if open_charge {
        return Ok(false);
    }
    let terms = crate::sla::contract_service_terms(tx, ticket_id).await?;
    if let Some(t) = terms
        && (t.get("manual_confirm").and_then(|v| v.as_bool()) == Some(true)
            || t.get("auto_close").and_then(|v| v.as_bool()) == Some(false))
    {
        return Ok(false);
    }
    Ok(true)
}

async fn remind_before_close(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    type AutoCloseRow = (Uuid, Uuid, i32, DateTime<Utc>, Option<Uuid>, Option<Uuid>);
    let rows: Vec<AutoCloseRow> = sqlx::query_as(
        "SELECT s.id, s.ticket_id, s.round_no, s.proposed_at, t.owner_id, t.group_id FROM svc_solution s JOIN svc_ticket t ON t.id = s.ticket_id WHERE s.response IS NULL AND s.close_type IS NULL AND s.close_due IS NOT NULL AND s.close_due > $1 AND s.proposed_at IS NOT NULL AND t.status = 'verify' LIMIT 100",
    )
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(hope_core::ApiError::internal)?;
    for (sid, tid, round_no, proposed_at, owner, group_id) in rows {
        let mut tx = pool.begin().await.map_err(hope_core::ApiError::internal)?;
        let val: Option<Value> = sqlx::query_scalar(
            "SELECT calendar_snapshot FROM svc_clock WHERE ticket_id = $1 ORDER BY round_no DESC, revision DESC LIMIT 1",
        )
        .bind(tid)
        .fetch_optional(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        let Some(val) = val else {
            tx.rollback().await.ok();
            continue;
        };
        let snap = ClockSnapshot::from_json(&val)?;
        let (_due, remind) = auto_close_deadline(&snap, proposed_at);
        if now < remind {
            tx.rollback().await.ok();
            continue;
        }
        let target_emp = match owner {
            Some(o) => Some(o),
            None => sqlx::query_scalar::<_, Uuid>("SELECT lead_id FROM svc_group WHERE id = $1")
                .bind(group_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(hope_core::ApiError::internal)?,
        };
        if let Some(emp) = target_emp
            && let Some(acc) = account_for_employee(&mut tx, emp).await?
        {
            notify_account(
                &mut tx,
                NotifyAccount {
                    object_type: "svc_solution",
                    object_id: sid,
                    node_key: "svc_auto_close_remind",
                    round_no,
                    account_id: acc,
                    title: "自动关闭前 1 个工作日提醒：请回访客户确认",
                    urgency: 2,
                    due_at: None,
                },
            )
            .await?;
        }
        tx.commit().await.map_err(hope_core::ApiError::internal)?;
    }
    Ok(())
}

async fn sla_alerts(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    // 首次超时：仅对计时中的 running 时钟记录 breach_at 并升级；暂停/等待客户期间不误报
    let breached: Vec<(Uuid, Uuid, i32, String)> = sqlx::query_as(
        "SELECT c.id, c.ticket_id, c.round_no, c.clock_type FROM svc_clock c WHERE c.status = 'running' AND c.stopped_at IS NULL AND c.breach_at IS NULL AND c.due_at IS NOT NULL AND c.due_at <= $1 LIMIT 100",
    )
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(hope_core::ApiError::internal)?;
    for (cid, tid, round_no, ctype) in breached {
        let mut tx = pool.begin().await.map_err(hope_core::ApiError::internal)?;
        let updated = sqlx::query(
            "UPDATE svc_clock SET breach_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND breach_at IS NULL",
        )
        .bind(cid)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?
        .rows_affected();
        if updated == 0 {
            tx.rollback().await.ok();
            continue;
        }
        let info: Option<(Option<Uuid>, Option<Uuid>, String)> = sqlx::query_as(
            "SELECT t.owner_id, t.group_id, t.title FROM svc_ticket t WHERE t.id = $1",
        )
        .bind(tid)
        .fetch_optional(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        if let Some((owner, group_id, title)) = info {
            let mut recipients = Vec::new();
            if let Some(o) = owner {
                recipients.push(o);
            }
            if let Some(gid) = group_id
                && let Some(lead) =
                    sqlx::query_scalar::<_, Uuid>("SELECT lead_id FROM svc_group WHERE id = $1")
                        .bind(gid)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(hope_core::ApiError::internal)?
                && !recipients.contains(&lead)
            {
                recipients.push(lead);
            }
            for emp in recipients {
                if let Some(acc) = account_for_employee(&mut tx, emp).await? {
                    let node = if ctype == "reply" {
                        "svc_reply_breach"
                    } else {
                        "svc_resolve_breach"
                    };
                    notify_account(
                        &mut tx,
                        NotifyAccount {
                            object_type: "svc_ticket",
                            object_id: tid,
                            node_key: node,
                            round_no,
                            account_id: acc,
                            title: &format!("工单 SLA 超时升级：{title}"),
                            urgency: 3,
                            due_at: Some(now),
                        },
                    )
                    .await?;
                }
            }
        }
        let audit = AuditEvent::allow(
            "worker:svc_sla_breach",
            "system:worker",
            "svc_clock.breach",
            "svc_clock",
            Some(cid),
            Some(json!({"ticket_id": tid, "clock_type": ctype})),
            now,
        );
        hope_db::audit::write_tx(&mut tx, &audit)
            .await
            .map_err(hope_core::ApiError::internal)?;
        tx.commit().await.map_err(hope_core::ApiError::internal)?;
    }
    // 80% 预警（desk_todo 唯一键幂等）
    let warned: Vec<(Uuid, Uuid, i32, String)> = sqlx::query_as(
        "SELECT c.id, c.ticket_id, c.round_no, c.clock_type FROM svc_clock c WHERE c.status = 'running' AND c.stopped_at IS NULL AND c.breach_at IS NULL AND c.warn_at IS NOT NULL AND c.warn_at <= $1 AND c.due_at > $1 LIMIT 100",
    )
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(hope_core::ApiError::internal)?;
    for (_cid, tid, round_no, ctype) in warned {
        let mut tx = pool.begin().await.map_err(hope_core::ApiError::internal)?;
        let info: Option<(Option<Uuid>, Option<Uuid>, String)> = sqlx::query_as(
            "SELECT t.owner_id, t.group_id, t.title FROM svc_ticket t WHERE t.id = $1",
        )
        .bind(tid)
        .fetch_optional(&mut *tx)
        .await
        .map_err(hope_core::ApiError::internal)?;
        if let Some((owner, group_id, title)) = info {
            if let Some(emp) = owner {
                if let Some(acc) = account_for_employee(&mut tx, emp).await? {
                    notify_account(
                        &mut tx,
                        NotifyAccount {
                            object_type: "svc_ticket",
                            object_id: tid,
                            node_key: if ctype == "reply" {
                                "svc_reply_warn"
                            } else {
                                "svc_resolve_warn"
                            },
                            round_no,
                            account_id: acc,
                            title: &format!("工单 SLA 即将超时（80%）：{title}"),
                            urgency: 2,
                            due_at: None,
                        },
                    )
                    .await?;
                }
            } else if let Some(gid) = group_id
                && let Some(lead) =
                    sqlx::query_scalar::<_, Uuid>("SELECT lead_id FROM svc_group WHERE id = $1")
                        .bind(gid)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(hope_core::ApiError::internal)?
                && let Some(acc) = account_for_employee(&mut tx, lead).await?
            {
                notify_account(
                    &mut tx,
                    NotifyAccount {
                        object_type: "svc_ticket",
                        object_id: tid,
                        node_key: if ctype == "reply" {
                            "svc_reply_warn"
                        } else {
                            "svc_resolve_warn"
                        },
                        round_no,
                        account_id: acc,
                        title: &format!("工单 SLA 即将超时（80%）：{title}"),
                        urgency: 2,
                        due_at: None,
                    },
                )
                .await?;
            }
        }
        tx.commit().await.map_err(hope_core::ApiError::internal)?;
    }
    Ok(())
}

use serde_json::Value;
