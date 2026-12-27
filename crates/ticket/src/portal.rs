use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Page, Principal, Realm};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};

use crate::service::{portal_member_ok, portal_ticket_visible};

fn cursor_err() -> ApiError {
    ApiError::new(400, "05_003_TICKET_SCOPE", "游标失效")
}

/// API-05-003 客户工单列表（严格按成员/站点/披露 scope 过滤）。
pub async fn list_tickets(
    pool: &PgPool,
    principal: &Principal,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<(Vec<Value>, Page)> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(
            403,
            "05_003_TICKET_SCOPE",
            "仅客户成员可访问",
        ));
    }
    let limit = match query.get("limit") {
        Some(raw) => raw
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|v| (1..=100).contains(v))
            .ok_or_else(|| ApiError::new(422, "05_003_TICKET_SCOPE", "limit 需在 1..=100"))?,
        None => 20,
    };
    let status_filter = query.get("status").map(|s| s.trim().to_string());
    if let Some(s) = &status_filter
        && !matches!(
            s.as_str(),
            "new" | "queued" | "working" | "input" | "verify" | "closed" | "cancelled"
        )
    {
        return Err(ApiError::new(422, "05_003_TICKET_SCOPE", "状态筛选非法"));
    }
    let category_filter = match query.get("category_id") {
        Some(raw) => Some(
            uuid::Uuid::parse_str(raw.trim())
                .map_err(|_| ApiError::new(422, "05_003_TICKET_SCOPE", "分类筛选非法"))?,
        ),
        None => None,
    };
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    let wctx = WriteCtx::new("", principal, now, "portal");
    let (member_id, customer_id) = portal_member_ok(&mut tx, &wctx, "05_003_TICKET_SCOPE").await?;
    let is_admin: bool =
        sqlx::query_scalar("SELECT member_role = 'admin' FROM iam_member WHERE id = $1")
            .bind(member_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ApiError::internal)?
            .unwrap_or(false);
    // 是否存在任何授权通道（本人提交 / 管理员 / 合同披露含工单）
    let has_channel: bool = if is_admin {
        true
    } else {
        let own: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM svc_ticket WHERE customer_id = $1 AND submitter_id = $2)",
        )
        .bind(customer_id)
        .bind(principal.account_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        if own {
            true
        } else {
            let scopes: Vec<Value> = sqlx::query_scalar(
                "SELECT d.scope FROM ct_disclosure d JOIN ct_version v ON v.id = d.version_id JOIN ct_contract c ON c.id = v.contract_id WHERE d.member_id = $1 AND d.revoked_at IS NULL",
            )
            .bind(member_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(ApiError::internal)?;
            scopes.iter().any(|scope| {
                scope.as_array().is_some_and(|arr| {
                    arr.iter().any(|v| {
                        matches!(
                            v.as_str(),
                            Some("tickets") | Some("ticket") | Some("service") | Some("all")
                        )
                    })
                })
            })
        }
    };
    if !has_channel {
        return Err(ApiError::new(422, "05_003_TICKET_SCOPE", "无服务范围"));
    }
    let cursor_key: Option<(DateTime<Utc>, uuid::Uuid)> =
        match query.get("cursor").filter(|s| !s.trim().is_empty()) {
            Some(raw) => {
                let parts: Vec<&str> = raw.trim().split(':').collect();
                if parts.len() != 3 || parts[0] != "c" {
                    return Err(cursor_err());
                }
                let micros: i64 = parts[1].parse().map_err(|_| cursor_err())?;
                let ts = DateTime::from_timestamp_micros(micros).ok_or_else(cursor_err)?;
                let id = uuid::Uuid::parse_str(parts[2]).map_err(|_| cursor_err())?;
                Some((ts, id))
            }
            None => None,
        };
    let mut clauses = vec!["t.customer_id = $1".to_string()];
    let mut idx = 2;
    if status_filter.is_some() {
        clauses.push(format!("t.status = ${idx}"));
        idx += 1;
    }
    if category_filter.is_some() {
        clauses.push(format!("t.category_id = ${idx}"));
        idx += 1;
    }
    if cursor_key.is_some() {
        clauses.push(format!("(t.updated_at, t.id) < (${idx}, ${})", idx + 1));
        idx += 2;
    }
    let sql = format!(
        "SELECT t.id, t.ticket_no, t.title, t.submitted_at, t.status, t.updated_at, t.submitter_id, t.site_id FROM svc_ticket t WHERE {} ORDER BY t.updated_at DESC, t.id DESC LIMIT ${}",
        clauses.join(" AND "),
        idx
    );
    let mut q = sqlx::query(&sql).bind(customer_id);
    if let Some(s) = &status_filter {
        q = q.bind(s);
    }
    if let Some(c) = category_filter {
        q = q.bind(c);
    }
    if let Some((ts, id)) = cursor_key {
        q = q.bind(ts).bind(id);
    }
    q = q.bind(limit + 1);
    let rows = q.fetch_all(&mut *tx).await.map_err(ApiError::internal)?;
    let has_more = rows.len() as i64 > limit;
    let mut items = Vec::new();
    let mut last_key = None;
    for (pos, row) in rows.into_iter().enumerate() {
        if pos as i64 >= limit {
            break;
        }
        let id: uuid::Uuid = row.try_get("id").map_err(ApiError::internal)?;
        let site_id: Option<uuid::Uuid> = row.try_get("site_id").map_err(ApiError::internal)?;
        // 站点准入：工单绑定站点时，客户会话站点须一致（无站点会话按授权站点集合）
        if let Some(t_site) = site_id {
            let site_ok = principal.site_id == Some(t_site)
                || (principal.site_id.is_none()
                    && (principal.allowed_site_ids.is_empty()
                        || principal.allowed_site_ids.contains(&t_site)));
            if !site_ok {
                continue;
            }
        }
        let submitter: uuid::Uuid = row.try_get("submitter_id").map_err(ApiError::internal)?;
        if !portal_ticket_visible(&mut tx, member_id, principal.account_id, id, submitter).await? {
            continue;
        }
        let updated_at: DateTime<Utc> = row.try_get("updated_at").map_err(ApiError::internal)?;
        last_key = Some((updated_at, id));
        items.push(json!({
            "id": id,
            "ticket_no": row.try_get::<String, _>("ticket_no").map_err(ApiError::internal)?,
            "title": row.try_get::<String, _>("title").map_err(ApiError::internal)?,
            "submitted_at": row.try_get::<DateTime<Utc>, _>("submitted_at").map_err(ApiError::internal)?,
            "status": row.try_get::<String, _>("status").map_err(ApiError::internal)?,
        }));
    }
    tx.commit().await.map_err(ApiError::internal)?;
    let next_cursor = if has_more {
        last_key.map(|(ts, id)| format!("c:{}:{}", ts.timestamp_micros(), id))
    } else {
        None
    };
    Ok((
        items,
        Page {
            has_more,
            next_cursor,
            total: None,
        },
    ))
}

/// API-05-004 客户查阅工单进度（不泄露内部备注/内部附件/内部派单轨迹）。
pub async fn view_ticket(
    pool: &PgPool,
    principal: &Principal,
    ticket_id: uuid::Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    if principal.realm != Realm::Customer {
        return Err(ApiError::new(
            403,
            "05_004_TICKET_HIDDEN",
            "仅客户成员可访问",
        ));
    }
    let mut tx = pool.begin().await.map_err(ApiError::internal)?;
    let wctx = WriteCtx::new("", principal, now, "portal");
    let (member_id, customer_id) = portal_member_ok(&mut tx, &wctx, "05_004_TICKET_HIDDEN").await?;
    type PortalTicketRow = (
        String,
        String,
        Option<DateTime<Utc>>,
        uuid::Uuid,
        uuid::Uuid,
        Option<uuid::Uuid>,
        i64,
        String,
    );
    let row: Option<PortalTicketRow> = sqlx::query_as(
        "SELECT ticket_no, status, feedback_at, customer_id, submitter_id, site_id, row_version, priority FROM svc_ticket WHERE id = $1",
    )
    .bind(ticket_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    let Some((ticket_no, status, feedback_at, t_customer, submitter, site_id, rv, _priority)) = row
    else {
        return Err(ApiError::new(422, "05_004_TICKET_HIDDEN", "工单不可见"));
    };
    if t_customer != customer_id {
        return Err(ApiError::new(422, "05_004_TICKET_HIDDEN", "工单不可见"));
    }
    if let Some(t_site) = site_id {
        let site_ok = principal.site_id == Some(t_site)
            || (principal.site_id.is_none()
                && (principal.allowed_site_ids.is_empty()
                    || principal.allowed_site_ids.contains(&t_site)));
        if !site_ok {
            return Err(ApiError::new(422, "05_004_TICKET_HIDDEN", "工单不可见"));
        }
    }
    if !portal_ticket_visible(
        &mut tx,
        member_id,
        principal.account_id,
        ticket_id,
        submitter,
    )
    .await?
    {
        return Err(ApiError::new(422, "05_004_TICKET_HIDDEN", "工单不可见"));
    }
    // 仅对客可见消息，内部备注与内部附件不外泄
    let msgs = sqlx::query(
        "SELECT id, kind, sent_at, body FROM svc_message WHERE ticket_id = $1 AND visibility = 'public' ORDER BY seq",
    )
    .bind(ticket_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(ApiError::internal)?;
    let mut messages = Vec::new();
    for m in msgs {
        let mid: uuid::Uuid = m.try_get("id").map_err(ApiError::internal)?;
        let files: Vec<uuid::Uuid> = sqlx::query_scalar(
            "SELECT file_id FROM svc_attachment WHERE ticket_id = $1 AND message_id = $2 AND visible = true ORDER BY created_at",
        )
        .bind(ticket_id)
        .bind(mid)
        .fetch_all(&mut *tx)
        .await
        .map_err(ApiError::internal)?;
        messages.push(json!({
            "sent_at": m.try_get::<DateTime<Utc>, _>("sent_at").map_err(ApiError::internal)?,
            "body": m.try_get::<String, _>("body").map_err(ApiError::internal)?,
            "file_ids": files,
        }));
    }
    let latest_sol: Option<(uuid::Uuid, Option<String>)> = if status == "verify"
        || status == "closed"
    {
        sqlx::query_as(
            "SELECT id, solution FROM svc_solution WHERE ticket_id = $1 ORDER BY round_no DESC LIMIT 1",
        )
        .bind(ticket_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::internal)?
    } else {
        None
    };
    let (solution_id, solution) = match latest_sol {
        Some((id, text)) => (Some(id), text),
        None => (None, None),
    };
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(json!({
        "ticket_no": ticket_no,
        "status": status,
        "feedback_at": feedback_at,
        "messages": messages,
        "solution_id": solution_id,
        "solution": solution,
        "row_version": rv,
    }))
}
