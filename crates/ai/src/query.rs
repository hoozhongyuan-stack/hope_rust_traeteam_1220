use std::collections::HashMap;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::access::{self};
use crate::models::ContextConversationReq;
use crate::models::ConversationActor;
use crate::provider;

async fn hp(
    pool: &PgPool,
    principal: &Principal,
    perm: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let mut c = pool.acquire().await.map_err(db)?;
    access::has_permission(&mut c, principal, perm, now).await
}
async fn csa(
    pool: &PgPool,
    principal: &Principal,
    conv_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let mut c = pool.acquire().await.map_err(db)?;
    access::conversation_still_authorized(&mut c, principal, conv_id, now).await
}
async fn cma(pool: &PgPool, principal: &Principal, now: DateTime<Utc>) -> AppResult<Option<Uuid>> {
    let mut c = pool.acquire().await.map_err(db)?;
    access::customer_member_active(&mut c, principal, now).await
}
async fn crmb(
    pool: &PgPool,
    principal: &Principal,
    conv_id: Uuid,
    msg_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let mut c = pool.acquire().await.map_err(db)?;
    access::can_read_message_body(&mut c, principal, conv_id, msg_id, now).await
}

fn db(e: sqlx::Error) -> ApiError {
    ApiError::internal(e)
}

struct ResDef {
    table: &'static str,
    prefix: &'static str,
    list_perm: &'static str,
    detail_perm: &'static str,
    detail_no: &'static str,
}

pub fn is_ai_resource(resource: &str) -> bool {
    res_def(resource).is_some()
}

fn res_def(resource: &str) -> Option<ResDef> {
    Some(match resource {
        "ai-agent" => ResDef {
            table: "ai_agent",
            prefix: "12_050",
            list_perm: "api.12.050",
            detail_perm: "api.12.068",
            detail_no: "068",
        },
        "ai-model" => ResDef {
            table: "ai_model",
            prefix: "12_051",
            list_perm: "api.12.051",
            detail_perm: "api.12.069",
            detail_no: "069",
        },
        "ai-version" => ResDef {
            table: "ai_version",
            prefix: "12_052",
            list_perm: "api.12.052",
            detail_perm: "api.12.070",
            detail_no: "070",
        },
        "ai-channel" => ResDef {
            table: "ai_channel",
            prefix: "12_053",
            list_perm: "api.12.053",
            detail_perm: "api.12.071",
            detail_no: "071",
        },
        "ai-knowledge" => ResDef {
            table: "ai_knowledge",
            prefix: "12_054",
            list_perm: "api.12.054",
            detail_perm: "api.12.072",
            detail_no: "072",
        },
        "ai-egress" => ResDef {
            table: "ai_egress",
            prefix: "12_055",
            list_perm: "api.12.055",
            detail_perm: "api.12.073",
            detail_no: "073",
        },
        "ai-tool" => ResDef {
            table: "ai_tool",
            prefix: "12_056",
            list_perm: "api.12.056",
            detail_perm: "api.12.074",
            detail_no: "074",
        },
        "ai-tool-scope" => ResDef {
            table: "ai_tool_scope",
            prefix: "12_057",
            list_perm: "api.12.057",
            detail_perm: "api.12.075",
            detail_no: "075",
        },
        "ai-conversation" => ResDef {
            table: "ai_conversation",
            prefix: "12_058",
            list_perm: "api.12.058",
            detail_perm: "api.12.076",
            detail_no: "076",
        },
        "ai-message" => ResDef {
            table: "ai_message",
            prefix: "12_059",
            list_perm: "api.12.059",
            detail_perm: "api.12.077",
            detail_no: "077",
        },
        "ai-call" => ResDef {
            table: "ai_call",
            prefix: "12_060",
            list_perm: "api.12.060",
            detail_perm: "api.12.078",
            detail_no: "078",
        },
        "ai-citation" => ResDef {
            table: "ai_citation",
            prefix: "12_061",
            list_perm: "api.12.061",
            detail_perm: "api.12.079",
            detail_no: "079",
        },
        "ai-operation" => ResDef {
            table: "ai_operation",
            prefix: "12_062",
            list_perm: "api.12.062",
            detail_perm: "api.12.080",
            detail_no: "080",
        },
        "ai-operation-item" => ResDef {
            table: "ai_operation_item",
            prefix: "12_063",
            list_perm: "api.12.063",
            detail_perm: "api.12.081",
            detail_no: "081",
        },
        "ai-quota" => ResDef {
            table: "ai_quota",
            prefix: "12_064",
            list_perm: "api.12.064",
            detail_perm: "api.12.082",
            detail_no: "082",
        },
        "ai-quota-hold" => ResDef {
            table: "ai_quota_hold",
            prefix: "12_065",
            list_perm: "api.12.065",
            detail_perm: "api.12.083",
            detail_no: "083",
        },
        "ai-handoff" => ResDef {
            table: "ai_handoff",
            prefix: "12_066",
            list_perm: "api.12.066",
            detail_perm: "api.12.084",
            detail_no: "084",
        },
        "ai-feedback" => ResDef {
            table: "ai_feedback",
            prefix: "12_067",
            list_perm: "api.12.067",
            detail_perm: "api.12.085",
            detail_no: "085",
        },
        _ => return None,
    })
}

fn parse_page(query: &HashMap<String, String>, cursor_code: &str) -> AppResult<(i64, i64)> {
    let cursor = query.get("cursor").map(|s| s.as_str()).unwrap_or("");
    let offset = if cursor.is_empty() {
        0
    } else {
        cursor
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 0)
            .ok_or_else(|| ApiError::new(400, cursor_code, "游标非法"))?
    };
    let limit = match query.get("limit") {
        Some(v) => v
            .parse::<i64>()
            .ok()
            .filter(|n| (1..=100).contains(n))
            .ok_or_else(|| ApiError::new(400, cursor_code, "limit 非法"))?,
        None => 20,
    };
    Ok((offset, limit))
}

fn string_field(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(String::from)
}

async fn is_admin(pool: &PgPool, principal: &Principal, now: DateTime<Utc>) -> AppResult<bool> {
    Ok(hp(pool, principal, "api.12.050", now).await?
        || hp(pool, principal, "api.12.062", now).await?)
}

async fn can_read_conversation(
    pool: &PgPool,
    principal: &Principal,
    conv_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if is_admin(pool, principal, now).await? {
        return Ok(true);
    }
    let Some(emp) = principal.employee_id else {
        return Ok(false);
    };
    let active_handoff: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_handoff WHERE conversation_id = $1 AND employee_id = $2 AND accepted_at IS NOT NULL AND ended_at IS NULL)",
    )
    .bind(conv_id)
    .bind(emp)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    if active_handoff {
        return Ok(true);
    }
    let own: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_conversation WHERE id = $1 AND account_id = $2)",
    )
    .bind(conv_id)
    .bind(principal.account_id)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    if own {
        return csa(pool, principal, conv_id, now).await;
    }
    Ok(false)
}

async fn can_read_message_row(
    pool: &PgPool,
    principal: &Principal,
    msg: &Value,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(conv) = msg
        .get("conversation_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
    else {
        return Ok(false);
    };
    if is_admin(pool, principal, now).await? {
        return Ok(true);
    }
    if !can_read_conversation(pool, principal, conv, now).await? {
        return Ok(false);
    }
    let Some(mid) = msg
        .get("id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
    else {
        return Ok(false);
    };
    let Some(emp) = principal.employee_id else {
        return Ok(false);
    };
    let qa: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_feedback WHERE message_id = $1 AND owner_id = $2)",
    )
    .bind(mid)
    .bind(emp)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    if qa {
        return Ok(true);
    }
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_handoff WHERE conversation_id = $1 AND employee_id = $2 AND accepted_at IS NOT NULL AND ended_at IS NULL)",
    )
    .bind(conv)
    .bind(emp)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    Ok(active)
}

async fn can_read_op(
    pool: &PgPool,
    principal: &Principal,
    op: &Value,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if is_admin(pool, principal, now).await? {
        return Ok(true);
    }
    let init = op
        .get("initiated_by")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok());
    Ok(init == Some(principal.account_id))
}

async fn citation_available(pool: &PgPool, chunk_id: Uuid, now: DateTime<Utc>) -> AppResult<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM kb_chunk ch
            JOIN kb_revision r ON r.id = ch.revision_id
            JOIN kb_entry e ON e.id = r.entry_id
            JOIN kb_space s ON s.id = e.space_id AND s.active
            WHERE ch.id = $1 AND ch.index_state = 'ready'
              AND r.state = 'approved' AND e.deleted_at IS NULL AND e.state = 'active'
              AND EXISTS(SELECT 1 FROM kb_publication p
                         WHERE p.revision_id = r.id AND p.state = 'active' AND p.revoked_at IS NULL
                           AND p.starts_at <= $2 AND (p.ends_at IS NULL OR p.ends_at > $2))
        )",
    )
    .bind(chunk_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(db)
}

async fn transform_row(
    pool: &PgPool,
    principal: &Principal,
    resource: &str,
    mut row: Value,
    now: DateTime<Utc>,
    is_detail: bool,
) -> AppResult<Option<Value>> {
    // 移除任何密钥类字段（即便未来表扩展也不下发）
    if let Some(o) = row.as_object_mut() {
        o.remove("credential_ref");
    }
    match resource {
        "ai-model" => {
            if let Some(conn_id) = row
                .get("connection_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
            {
                let active: Option<(bool, Option<DateTime<Utc>>)> =
                    sqlx::query_as("SELECT active, expires_at FROM sys_connection WHERE id = $1")
                        .bind(conn_id)
                        .fetch_optional(pool)
                        .await
                        .map_err(db)?;
                let ca = active.is_some_and(|(a, e)| a && e.is_none_or(|x| x > now));
                if let Some(o) = row.as_object_mut() {
                    o.insert("connection_active".into(), json!(ca));
                }
            }
        }
        "ai-egress" => {
            let revoked = row.get("revoked_at").and_then(|v| v.as_str()).is_some();
            let starts = row
                .get("starts_at")
                .and_then(|v| v.as_str())
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            let ends = row
                .get("ends_at")
                .and_then(|v| v.as_str())
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            let validity = if revoked {
                "revoked"
            } else if starts.is_some_and(|s| now < s) {
                "planned"
            } else if ends.is_some_and(|e| now >= e) {
                "expired"
            } else {
                "active"
            };
            if let Some(o) = row.as_object_mut() {
                o.insert("validity".into(), json!(validity));
            }
        }
        "ai-version" if is_detail => {
            let vid = row
                .get("id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let Some(vid) = vid {
                let knowledge = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>, Option<Value>)>(
                    "SELECT id, space_id, folder_id, conditions FROM ai_knowledge WHERE version_id = $1 ORDER BY id",
                )
                .bind(vid)
                .fetch_all(pool)
                .await
                .map_err(db)?;
                let k_json: Vec<Value> = knowledge
                    .into_iter()
                    .map(|(id, sid, fid, cond)| {
                        json!({"id": id, "space_id": sid, "folder_id": fid, "conditions": cond.unwrap_or_else(|| json!({}))})
                    })
                    .collect();
                let tools = sqlx::query(
                    "SELECT s.id, s.tool_id, s.scope, s.max_items::bigint AS max_items, t.code, t.method, t.mode, t.permission, t.enabled
                     FROM ai_tool_scope s JOIN ai_tool t ON t.id = s.tool_id WHERE s.version_id = $1 ORDER BY s.id",
                )
                .bind(vid)
                .fetch_all(pool)
                .await
                .map_err(db)?;
                let t_json: Vec<Value> = tools
                    .iter()
                    .map(|r| {
                        json!({
                            "id": r.try_get::<Uuid,_>("id").ok(),
                            "tool_id": r.try_get::<Uuid,_>("tool_id").ok(),
                            "code": r.try_get::<String,_>("code").ok(),
                            "method": r.try_get::<String,_>("method").ok(),
                            "mode": r.try_get::<String,_>("mode").ok(),
                            "permission": r.try_get::<String,_>("permission").ok(),
                            "enabled": r.try_get::<bool,_>("enabled").ok(),
                            "scope": r.try_get::<Value,_>("scope").ok(),
                            "max_items": r.try_get::<i64,_>("max_items").ok(),
                        })
                    })
                    .collect();
                // P0 S13：070 补 instructions/policy/tools（knowledge 一并返回）
                if let Some(o) = row.as_object_mut() {
                    o.insert("knowledge".into(), Value::Array(k_json));
                    o.insert("tools".into(), Value::Array(t_json));
                }
            }
        }
        "ai-conversation" => {
            let cid = row
                .get("id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let Some(cid) = cid {
                let last_seq: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(MAX(seq), 0)::bigint FROM ai_message WHERE conversation_id = $1",
                )
                .bind(cid)
                .fetch_one(pool)
                .await
                .map_err(db)?;
                if let Some(o) = row.as_object_mut() {
                    o.insert("last_seq".into(), json!(last_seq));
                }
                if !can_read_conversation(pool, principal, cid, now).await? {
                    return Ok(None);
                }
            }
        }
        "ai-message" => {
            let Some(conv) = row
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
            else {
                return Ok(None);
            };
            if !can_read_message_row(pool, principal, &row, now).await? {
                return Ok(None);
            }
            let state = string_field(&row, "state").unwrap_or_default();
            let msg_id = row
                .get("id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            let mut body_allowed = true;
            if state == "purged" {
                body_allowed = false;
            } else if !is_admin(pool, principal, now).await? {
                let uid = msg_id.unwrap_or(Uuid::nil());
                body_allowed = crmb(pool, principal, conv, uid, now).await?;
            }
            if let Some(o) = row.as_object_mut() {
                if !body_allowed {
                    o.insert("body".into(), Value::Null);
                }
                // P0 S14：059/077 强制包含 seq/role/body
                if let Some(s) = o.get("seq").cloned() {
                    o.insert("seq".into(), s);
                }
            }
        }
        "ai-citation" => {
            let chunk_id = row
                .get("chunk_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            let ok = match chunk_id {
                Some(cid) => citation_available(pool, cid, now).await?,
                None => false,
            };
            let call_uuid = row
                .get("call_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let Some(cid) = call_uuid {
                let out_msg: Option<Uuid> =
                    sqlx::query_scalar("SELECT output_id FROM ai_call WHERE id = $1")
                        .bind(cid)
                        .fetch_optional(pool)
                        .await
                        .map_err(db)?
                        .flatten();
                if let Some(o) = row.as_object_mut() {
                    o.insert("message_id".into(), json!(out_msg));
                    o.insert(
                        "locator".into(),
                        o.get("locator").cloned().unwrap_or(Value::Null),
                    );
                }
            }
            if let Some(o) = row.as_object_mut() {
                o.insert("source_available".into(), json!(ok));
                if !ok {
                    o.insert("label".into(), json!("引用已失效"));
                    o.insert("locator".into(), Value::Null);
                }
            }
            // 调用所属会话可见性
            if let Some(call_id) = call_uuid {
                let conv: Option<Uuid> = sqlx::query_scalar(
                    "SELECT c.conversation_id FROM ai_call k JOIN ai_message c ON c.id = k.output_id WHERE k.id = $1",
                )
                .bind(call_id)
                .fetch_optional(pool)
                .await
                .map_err(db)?;
                if let Some(cid) = conv
                    && !can_read_conversation(pool, principal, cid, now).await?
                {
                    return Ok(None);
                }
            }
        }
        "ai-operation" => {
            if !can_read_op(pool, principal, &row, now).await? {
                return Ok(None);
            }
        }
        "ai-operation-item" => {
            let op_id = row
                .get("operation_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let Some(op_id) = op_id {
                let op: Option<Value> =
                    sqlx::query_scalar("SELECT to_jsonb(o) FROM ai_operation o WHERE o.id = $1")
                        .bind(op_id)
                        .fetch_optional(pool)
                        .await
                        .map_err(db)?;
                let Some(op) = op else { return Ok(None) };
                if !can_read_op(pool, principal, &op, now).await? {
                    return Ok(None);
                }
            }
        }
        "ai-handoff" => {
            let cid = row
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let Some(cid) = cid
                && !can_read_conversation(pool, principal, cid, now).await?
            {
                return Ok(None);
            }
            let accepted = row.get("accepted_at").and_then(|v| v.as_str()).is_some();
            let ended = row.get("ended_at").and_then(|v| v.as_str()).is_some();
            let emp = row
                .get("employee_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let Some(o) = row.as_object_mut() {
                let progress = if ended {
                    "closed"
                } else if accepted && emp.is_some() {
                    "active"
                } else {
                    "waiting"
                };
                o.insert("progress".into(), json!(progress));
            }
        }
        "ai-feedback" if !is_admin(pool, principal, now).await? => {
            let owner = row
                .get("owner_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if owner != principal.employee_id {
                return Ok(None);
            }
        }
        _ => {}
    }
    Ok(Some(row))
}

pub async fn list_records(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    resource: &str,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let Some(def) = res_def(resource) else {
        return Err(ApiError::not_found());
    };
    access::authorize_ai(pool, req_id, principal, def.list_perm, now).await?;
    let (offset, limit) = parse_page(query, &format!("{}_CURSOR", def.prefix))?;
    let mut clauses: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    let filters: &[(&str, &str)] = match resource {
        "ai-version" | "ai-channel" | "ai-knowledge" | "ai-tool-scope" => {
            &[("agent_id", "agent_id"), ("version_id", "version_id")]
        }
        "ai-message" | "ai-citation" => &[("conversation_id", "conversation_id")],
        "ai-operation-item" => &[("operation_id", "operation_id")],
        "ai-quota-hold" => &[("quota_id", "quota_id")],
        "ai-handoff" | "ai-feedback" => &[("conversation_id", "conversation_id")],
        _ => &[("state", "state")],
    };
    for (qk, col) in filters {
        if let Some(v) = query.get(*qk) {
            if matches!(
                *qk,
                "agent_id" | "version_id" | "conversation_id" | "operation_id" | "quota_id"
            ) && Uuid::parse_str(v).is_err()
            {
                continue;
            }
            binds.push(v.clone());
            clauses.push(format!("{col}::text = ${}", binds.len()));
        }
    }
    if resource == "ai-handoff"
        && let Some(qk) = query.get("progress")
    {
        binds.push(qk.clone());
        let idx = binds.len();
        match qk.as_str() {
            "waiting" => clauses.push(format!(
                "(employee_id IS NULL AND ended_at IS NULL) AND ${idx} IS NOT NULL"
            )),
            "active" => clauses.push(format!(
                "(employee_id IS NOT NULL AND ended_at IS NULL) AND ${idx} IS NOT NULL"
            )),
            "closed" => clauses.push(format!("ended_at IS NOT NULL AND ${idx} IS NOT NULL")),
            _ => {}
        }
    }
    if resource == "ai-citation" {
        if let Some(v) = query.get("call_id")
            && Uuid::parse_str(v).is_ok()
        {
            binds.push(v.clone());
            clauses.push(format!("call_id::text = ${}", binds.len()));
        }
        if let Some(v) = query.get("chunk_id")
            && Uuid::parse_str(v).is_ok()
        {
            binds.push(v.clone());
            clauses.push(format!("chunk_id::text = ${}", binds.len()));
        }
        if let Some(v) = query.get("message_id")
            && Uuid::parse_str(v).is_ok()
        {
            binds.push(v.clone());
            clauses.push(format!(
                "call_id IN (SELECT k.id FROM ai_call k WHERE k.output_id = ${}::uuid)",
                binds.len()
            ));
        }
    }
    if resource == "ai-egress"
        && let Some(v) = query.get("connection_id")
        && Uuid::parse_str(v).is_ok()
    {
        binds.push(v.clone());
        clauses.push(format!("connection_id::text = ${}", binds.len()));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let limit_idx = binds.len() + 1;
    let offset_idx = binds.len() + 2;
    let sql = format!(
        "SELECT to_jsonb(t) AS j FROM {} t {} ORDER BY t.created_at DESC, t.id DESC LIMIT ${limit_idx} OFFSET ${offset_idx}",
        def.table, where_sql
    );
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    let rows = q
        .bind(limit + 1)
        .bind(offset)
        .fetch_all(pool)
        .await
        .map_err(db)?;
    let mut items = Vec::new();
    for r in rows {
        let j: Value = r.try_get("j").map_err(db)?;
        if let Some(t) = transform_row(pool, principal, resource, j, now, false).await? {
            items.push(t);
        }
    }
    let has_more = items.len() as i64 > limit;
    if has_more {
        items.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        Some((offset + limit).to_string())
    } else {
        None
    };
    Ok(json!({
        "items": items,
        "page": {"has_more": has_more, "next_cursor": next_cursor}
    }))
}

pub async fn get_record(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    resource: &str,
    id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let Some(def) = res_def(resource) else {
        return Err(ApiError::not_found());
    };
    access::authorize_ai(pool, req_id, principal, def.detail_perm, now).await?;
    let sql = format!(
        "SELECT to_jsonb(t) AS j FROM {} t WHERE t.id = $1",
        def.table
    );
    let row = sqlx::query(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(ApiError::new(
            404,
            format!("{}_HIDDEN", def.prefix),
            "记录不存在或不可见",
        ));
    };
    let j: Value = row.try_get("j").map_err(db)?;
    // P0 S13：070 版本详情必须带 instructions/policy/tools（来自原行）
    let transformed = transform_row(pool, principal, resource, j, now, true).await?;
    match transformed {
        Some(v) => Ok(v),
        None => Err(ApiError::new(
            404,
            format!("12_{}_HIDDEN", def.detail_no),
            "记录不存在或不可见",
        )),
    }
}

// ---------------------------------------------------------------------------
// 会话增量读取 / 详情 / 流
// ---------------------------------------------------------------------------
/// G14 旧会话重验：按目标原单重新执行逐对象与字段 authorize（调岗/撤权后不得继续读）。
async fn context_subject_ok(
    pool: &PgPool,
    principal: &Principal,
    subject: &Value,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(resource) = subject.get("resource").and_then(|v| v.as_str()) else {
        return Ok(true);
    };
    let Some(oid) = subject
        .get("object_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
    else {
        return Ok(false);
    };
    let Some(sv) = subject.get("source_version").and_then(|v| v.as_i64()) else {
        return Ok(false);
    };
    let fk: Vec<String> = subject
        .get("field_keys")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let (table, allowed): (&str, &[&str]) = match resource {
        "crm_customer" => (
            "crm_customer",
            &[
                "name",
                "lifecycle",
                "owner_id",
                "grade",
                "risk",
                "cooperation",
                "service_state",
                "profile",
                "demand",
                "region",
                "industry",
            ],
        ),
        "crm_opportunity" => (
            "crm_opportunity",
            &[
                "code",
                "name",
                "state",
                "expected",
                "probability",
                "close_on",
                "owner_id",
                "customer_id",
                "stage_id",
                "remark",
            ],
        ),
        "crm_lead" => (
            "crm_lead",
            &[
                "code",
                "title",
                "status",
                "company",
                "region",
                "industry",
                "demand",
                "budget_low",
                "budget_high",
                "owner_id",
            ],
        ),
        "ct_contract" => (
            "ct_contract",
            &[
                "contract_no",
                "name",
                "state",
                "total_amount",
                "customer_id",
                "start_on",
                "end_on",
            ],
        ),
        "svc_ticket" => (
            "svc_ticket",
            &[
                "ticket_no",
                "title",
                "status",
                "priority",
                "customer_id",
                "category_id",
                "owner_id",
                "details",
            ],
        ),
        _ => return Ok(false),
    };
    if fk.is_empty() || fk.iter().any(|f| !allowed.contains(&f.as_str())) {
        return Ok(false);
    }
    let mut conn = pool.acquire().await.map_err(db)?;
    let rules =
        hope_iam::load_rules_in(&mut conn, principal.account_id, principal.member_id, now).await?;
    let has_read = rules.iter().any(|r| {
        r.effect == hope_core::Effect::Allow
            && (r.resource == table || r.resource == "*")
            && matches!(r.action.as_str(), "*" | "read" | "list")
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    });
    drop(conn);
    if !has_read {
        return Ok(false);
    }
    let cur: Option<i64> =
        sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
            .bind(oid)
            .fetch_optional(pool)
            .await
            .map_err(db)?;
    if cur != Some(sv) {
        return Ok(false);
    }
    let target = match hope_iam::load_target(pool, table, oid, now).await {
        Ok(t) => t,
        Err(e) if e.status == 404 => return Ok(false),
        Err(e) => return Err(e),
    };
    let decision = hope_iam::authorize(pool, principal, &target, table, "read", now).await?;
    if !decision.allowed {
        return Ok(false);
    }
    for f in &fk {
        if matches!(
            hope_core::field_mode(&decision.fields, f),
            Some("hidden" | "deny")
        ) {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn verify_conversation_actor(
    pool: &PgPool,
    principal: &Principal,
    actor: &ConversationActor,
    conversation_id: Uuid,
    code: &str,
    now: DateTime<Utc>,
) -> AppResult<(String, i64, Option<Value>)> {
    let row = sqlx::query(
        "SELECT account_id, visitor_key, member_id, state, row_version, subject,
                (SELECT site_id FROM ai_channel WHERE id = ai_conversation.channel_id) AS site_id
         FROM ai_conversation WHERE id = $1",
    )
    .bind(conversation_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(ApiError::new(
            401,
            format!("12_{code}_SESSION"),
            "会话不可用",
        ));
    };
    let account_id: Option<Uuid> = row.try_get("account_id").ok().flatten();
    let visitor_key: Option<String> = row.try_get("visitor_key").ok().flatten();
    let member_id: Option<Uuid> = row.try_get("member_id").ok().flatten();
    let state: String = row.try_get("state").map_err(db)?;
    let row_version: i64 = row.try_get("row_version").map_err(db)?;
    let subject: Option<Value> = row.try_get("subject").ok().flatten();
    let site_id: Option<Uuid> = row.try_get("site_id").ok().flatten();
    let ok = match actor.realm {
        "public" => {
            visitor_key.as_deref() == actor.visitor_key.as_deref()
                && actor.site_id.is_some()
                && site_id == actor.site_id
        }
        "portal" => {
            account_id == actor.account_id
                && actor.member_id.is_some()
                && (member_id.is_none() || member_id == actor.member_id)
                && cma(pool, principal, now).await?.is_some()
        }
        _ => {
            account_id == Some(principal.account_id)
                && csa(pool, principal, conversation_id, now).await?
        }
    };
    let ok = if ok && actor.realm == "staff" {
        match subject.as_ref() {
            Some(s) => context_subject_ok(pool, principal, s, now).await?,
            None => true,
        }
    } else {
        ok
    };
    if !ok {
        if matches!(code, "030" | "031" | "032") {
            return Err(ApiError::new(
                401,
                format!("12_{code}_SESSION"),
                "会话不可用",
            ));
        }
        return Err(ApiError::new(
            422,
            format!("12_{code}_CHAT_SCOPE"),
            "会话不可访问或权限已失效",
        ));
    }
    Ok((state, row_version, subject))
}

pub async fn conversation_detail(
    pool: &PgPool,
    principal: &Principal,
    actor: &ConversationActor,
    conversation_id: Uuid,
    code: &str,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let (state, row_version, _subject) =
        verify_conversation_actor(pool, principal, actor, conversation_id, code, now).await?;
    let last_seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), 0)::bigint FROM ai_message WHERE conversation_id = $1",
    )
    .bind(conversation_id)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    Ok(
        json!({"id": conversation_id, "state": state, "last_seq": last_seq, "row_version": row_version}),
    )
}

async fn citations_for_call(
    pool: &PgPool,
    call_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT c.id, c.label, c.locator, c.seq, c.chunk_id, ch.revision_id
         FROM ai_citation c LEFT JOIN kb_chunk ch ON ch.id = c.chunk_id
         WHERE c.call_id = $1 ORDER BY c.seq",
    )
    .bind(call_id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let mut out = Vec::new();
    for r in rows {
        let chunk_id: Option<Uuid> = r.try_get("chunk_id").ok().flatten();
        let available = match chunk_id {
            Some(cid) => citation_available(pool, cid, now).await?,
            None => false,
        };
        if !available {
            out.push(json!({
                "label": "引用已失效",
                "revision_id": r.try_get::<Option<Uuid>,_>("revision_id").ok().flatten(),
                "locator": null,
                "source_available": false,
            }));
            continue;
        }
        out.push(json!({
            "label": r.try_get::<String,_>("label").unwrap_or_default(),
            "revision_id": r.try_get::<Option<Uuid>,_>("revision_id").ok().flatten(),
            "locator": r.try_get::<Option<String>,_>("locator").ok().flatten(),
            "source_available": true,
        }));
    }
    Ok(out)
}

pub struct ReadReq<'a> {
    pub after: i64,
    pub cursor: Option<&'a str>,
    pub limit: i64,
    pub code: &'a str,
}

pub async fn read_messages(
    pool: &PgPool,
    principal: &Principal,
    actor: &ConversationActor,
    conversation_id: Uuid,
    req: ReadReq<'_>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    let ReadReq {
        after,
        cursor,
        limit,
        code,
    } = req;
    let _ = verify_conversation_actor(pool, principal, actor, conversation_id, code, now).await?;
    let offset = match cursor {
        Some(c) if !c.is_empty() => c
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 0)
            .ok_or_else(|| ApiError::new(400, format!("12_{code}_CURSOR"), "游标非法"))?,
        _ => 0,
    };
    let limit = limit.clamp(1, 100);
    let rows = sqlx::query(
        "SELECT m.id, m.seq::bigint AS seq, m.role, m.body, m.state,
                (SELECT k.id FROM ai_call k WHERE k.output_id = m.id ORDER BY k.created_at DESC LIMIT 1) AS call_id
         FROM ai_message m WHERE m.conversation_id = $1 AND m.seq > $2
         ORDER BY m.seq LIMIT $3 OFFSET $4",
    )
    .bind(conversation_id)
    .bind(after)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let has_more = rows.len() as i64 > limit;
    let take = if has_more { limit as usize } else { rows.len() };
    let mut items = Vec::new();
    for r in rows.iter().take(take) {
        let id: Uuid = r.try_get("id").map_err(db)?;
        let seq: i64 = r.try_get("seq").map_err(db)?;
        let role: String = r.try_get("role").map_err(db)?;
        let state: String = r.try_get("state").map_err(db)?;
        let body: Option<String> = r.try_get("body").ok().flatten();
        let call_id: Option<Uuid> = r.try_get("call_id").ok().flatten();
        let citations = match call_id {
            Some(cid) => citations_for_call(pool, cid, now).await?,
            None => Vec::new(),
        };
        let body = if state == "purged" { None } else { body };
        items.push(json!({
            "message_id": id,
            "seq": seq,
            "role": role,
            "body": body,
            "state": state,
            "citations": citations,
        }));
    }
    let next_cursor = if has_more {
        Some((offset + limit).to_string())
    } else {
        None
    };
    Ok(json!({"items": items, "page": {"has_more": has_more, "next_cursor": next_cursor}}))
}

pub async fn stream_payload(
    pool: &PgPool,
    principal: &Principal,
    actor: &ConversationActor,
    conversation_id: Uuid,
    after: i64,
    code: &str,
    now: DateTime<Utc>,
) -> AppResult<String> {
    let (state, _, _) =
        verify_conversation_actor(pool, principal, actor, conversation_id, code, now).await?;
    if state == "closed" {
        return Err(ApiError::new(
            409,
            format!("12_{code}_STREAM"),
            "会话已结束，无法继续订阅",
        ));
    }
    let data = read_messages(
        pool,
        principal,
        actor,
        conversation_id,
        ReadReq {
            after,
            cursor: None,
            limit: 100,
            code,
        },
        now,
    )
    .await?;
    let mut out = String::new();
    if let Some(items) = data.get("items").and_then(|v| v.as_array()) {
        for it in items {
            let seq = it.get("seq").and_then(|v| v.as_i64()).unwrap_or(0);
            let event_id = format!("{seq}");
            let message_id = it
                .get("message_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let text: String = it
                .get("body")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(4000)
                .collect();
            let mut ev = it.clone();
            if let Some(o) = ev.as_object_mut() {
                o.insert("event_id".into(), json!(event_id));
                o.insert("message_id".into(), json!(message_id));
                o.insert("kind".into(), json!("delta"));
                o.insert("text".into(), json!(text));
                o.insert("seq".into(), json!(seq));
            }
            out.push_str(&format!("id: {seq}\nevent: message\ndata: {ev}\n\n"));
        }
    }
    out.push_str("event: done\ndata: {\"event_id\":\"done\",\"kind\":\"done\",\"text\":\"\"}\n\n");
    Ok(out)
}

// ---------------------------------------------------------------------------
// 补口：088 连接下拉 / 091 待接队列 / 092 本人操作单列表 / 093 本人操作单详情
// ---------------------------------------------------------------------------
pub async fn connections(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    active: Option<bool>,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    access::authorize_ai(pool, req_id, principal, "api.12.088", now).await?;
    let (offset, limit) = parse_page(query, "12_088_CURSOR")?;
    let rows = sqlx::query(
        "SELECT id, code, environment, provider, endpoint, active, expires_at
         FROM sys_connection
         WHERE ($1::bool IS NULL OR active = $1)
         ORDER BY created_at DESC, id DESC LIMIT $2 OFFSET $3",
    )
    .bind(active)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let has_more = rows.len() as i64 > limit;
    let take = if has_more { limit as usize } else { rows.len() };
    let items: Vec<Value> = rows
        .iter()
        .take(take)
        .map(|r| {
            json!({
                "id": r.try_get::<Uuid,_>("id").ok(),
                "code": r.try_get::<String,_>("code").ok(),
                "environment": r.try_get::<String,_>("environment").ok(),
                "provider": r.try_get::<String,_>("provider").ok(),
                "endpoint": r.try_get::<String,_>("endpoint").ok(),
                "active": r.try_get::<bool,_>("active").ok(),
                "expires_at": r.try_get::<Option<DateTime<Utc>>,_>("expires_at").ok().flatten(),
            })
        })
        .collect();
    Ok(
        json!({"items": items, "page": {"has_more": has_more, "next_cursor": if has_more { Some((offset + limit).to_string()) } else { None }}}),
    )
}

pub async fn handoff_queue(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    access::authorize_ai(pool, req_id, principal, "api.12.091", now).await?;
    let (offset, limit) = parse_page(query, "12_091_CURSOR")?;
    let limit = limit.min(50);
    let site_filter = match query.get("site_id") {
        Some(s) => {
            let sid = Uuid::parse_str(s)
                .map_err(|_| ApiError::new(422, "12_091_FILTER", "站点筛选非法"))?;
            let allowed = principal.allowed_site_ids.contains(&sid)
                || principal.site_id == Some(sid)
                || principal.allowed_site_ids.is_empty() && principal.site_id.is_none();
            if !allowed {
                return Err(ApiError::new(422, "12_091_FILTER", "站点超出授权范围"));
            }
            Some(sid)
        }
        None => None,
    };
    let progress = query.get("progress").map(|s| s.as_str()).unwrap_or("");
    if !progress.is_empty() && !matches!(progress, "waiting" | "mine" | "closed") {
        return Err(ApiError::new(422, "12_091_FILTER", "progress 非法"));
    }
    let emp = principal.employee_id;
    // 未显式筛选时按当前员工授权站点收敛；仅组织级（无站点约束）可见全站点
    let site_scope: Option<Vec<Uuid>> =
        if !principal.allowed_site_ids.is_empty() || principal.site_id.is_some() {
            let mut v = principal.allowed_site_ids.clone();
            if let Some(s) = principal.site_id
                && !v.contains(&s)
            {
                v.push(s);
            }
            Some(v)
        } else {
            None
        };
    let rows = sqlx::query(
        "SELECT h.id, h.conversation_id, h.reason, h.employee_id, h.accepted_at, h.ended_at,
                h.row_version, h.created_at, c.row_version AS conv_version,
                (SELECT ch.site_id FROM ai_channel ch WHERE ch.id = c.channel_id) AS site_id
         FROM ai_handoff h JOIN ai_conversation c ON c.id = h.conversation_id
         WHERE ($1::uuid IS NULL OR (SELECT ch.site_id FROM ai_channel ch WHERE ch.id = c.channel_id) = $1)
           AND ($6::uuid[] IS NULL OR (SELECT ch.site_id FROM ai_channel ch WHERE ch.id = c.channel_id) = ANY($6))
           AND (
             $2 = '' OR
             ($2 = 'waiting' AND h.employee_id IS NULL AND h.ended_at IS NULL) OR
             ($2 = 'mine' AND h.employee_id = $3 AND h.ended_at IS NULL) OR
             ($2 = 'closed' AND h.ended_at IS NOT NULL)
           )
         ORDER BY h.created_at DESC, h.id DESC LIMIT $4 OFFSET $5",
    )
    .bind(site_filter)
    .bind(progress)
    .bind(emp)
    .bind(limit + 1)
    .bind(offset)
    .bind(site_scope)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let has_more = rows.len() as i64 > limit;
    let take = if has_more { limit as usize } else { rows.len() };
    let mut items = Vec::new();
    for r in rows.iter().take(take) {
        let created: DateTime<Utc> = r.try_get("created_at").map_err(db)?;
        let accepted: Option<DateTime<Utc>> = r.try_get("accepted_at").ok().flatten();
        let ended: Option<DateTime<Utc>> = r.try_get("ended_at").ok().flatten();
        let employee: Option<Uuid> = r.try_get("employee_id").ok().flatten();
        let prog = if ended.is_some() {
            "closed"
        } else if accepted.is_some() && employee.is_some() {
            "active"
        } else {
            "waiting"
        };
        let reason: String = r.try_get("reason").unwrap_or_default();
        let masked: String = provider::mask_sensitive(&reason).chars().take(80).collect();
        let wait = (now - created).num_seconds().max(0);
        let rv: i64 = r.try_get("row_version").map_err(db)?;
        items.push(json!({
            "handoff_id": r.try_get::<Uuid,_>("id").ok(),
            "conversation_id": r.try_get::<Uuid,_>("conversation_id").ok(),
            "site_id": r.try_get::<Option<Uuid>,_>("site_id").ok().flatten(),
            "progress": prog,
            "reason_summary": masked,
            "waiting_seconds": wait,
            "conversation_row_version": r.try_get::<i64,_>("conv_version").ok(),
            "row_version": rv,
            "etag": format!("\"{rv}\""),
            "created_at": created,
        }));
    }
    Ok(
        json!({"items": items, "page": {"has_more": has_more, "next_cursor": if has_more { Some((offset + limit).to_string()) } else { None }}}),
    )
}

pub async fn my_operations(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    access::authorize_ai(pool, req_id, principal, "api.12.092", now).await?;
    let (offset, limit) = parse_page(query, "12_092_CURSOR")?;
    let state = query.get("state").map(|s| s.as_str()).unwrap_or("");
    let states = [
        "preview",
        "confirming",
        "reviewing",
        "running",
        "success",
        "partial",
        "failed",
        "unknown",
        "invalid",
    ];
    if !state.is_empty() && !states.contains(&state) {
        return Err(ApiError::new(422, "12_092_FILTER", "状态筛选非法"));
    }
    let rows = sqlx::query(
        "SELECT o.id, o.state, o.tool_id, o.approval_id, o.created_at, o.updated_at, o.row_version, t.code AS tool_code
         FROM ai_operation o LEFT JOIN ai_tool t ON t.id = o.tool_id
         WHERE o.initiated_by = $1 AND ($2 = '' OR o.state = $2)
         ORDER BY o.created_at DESC, o.id DESC LIMIT $3 OFFSET $4",
    )
    .bind(principal.account_id)
    .bind(state)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let has_more = rows.len() as i64 > limit;
    let take = if has_more { limit as usize } else { rows.len() };
    let items: Vec<Value> = rows
        .iter()
        .take(take)
        .map(|r| {
            json!({
                "operation_id": r.try_get::<Uuid,_>("id").ok(),
                "state": r.try_get::<String,_>("state").ok(),
                "tool_id": r.try_get::<Uuid,_>("tool_id").ok(),
                "tool_label": r.try_get::<Option<String>,_>("tool_code").ok().flatten(),
                "approval_id": r.try_get::<Option<Uuid>,_>("approval_id").ok().flatten(),
                "created_at": r.try_get::<DateTime<Utc>,_>("created_at").ok(),
                "updated_at": r.try_get::<DateTime<Utc>,_>("updated_at").ok(),
                "row_version": r.try_get::<i64,_>("row_version").ok(),
            })
        })
        .collect();
    Ok(
        json!({"items": items, "page": {"has_more": has_more, "next_cursor": if has_more { Some((offset + limit).to_string()) } else { None }}}),
    )
}

fn mask_json(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(provider::mask_sensitive(&s)),
        Value::Array(a) => Value::Array(a.into_iter().map(mask_json).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, mask_json(v))).collect()),
        other => other,
    }
}

pub async fn my_operation_detail(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    op_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    access::authorize_ai(pool, req_id, principal, "api.12.093", now).await?;
    let row = sqlx::query(
        "SELECT o.id, o.state, o.tool_id, o.approval_id, o.confirmed_at, o.row_version, o.preview, o.initiated_by, t.code AS tool_code
         FROM ai_operation o LEFT JOIN ai_tool t ON t.id = o.tool_id WHERE o.id = $1",
    )
    .bind(op_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(ApiError::new(404, "12_093_HIDDEN", "记录不存在或非本人"));
    };
    let init: Option<Uuid> = row.try_get("initiated_by").ok().flatten();
    if init != Some(principal.account_id) {
        return Err(ApiError::new(404, "12_093_HIDDEN", "记录不存在或非本人"));
    }
    let preview: Value = row.try_get("preview").unwrap_or(Value::Null);
    let preview = mask_json(preview);
    let items = sqlx::query(
        "SELECT id, seq::bigint AS seq, resource, object_id, expected_version, result_ref, state, reason
         FROM ai_operation_item WHERE operation_id = $1 ORDER BY seq",
    )
    .bind(op_id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let item_json: Vec<Value> = items
        .iter()
        .map(|r| {
            let reason: Option<String> = r.try_get("reason").ok().flatten();
            json!({
                "id": r.try_get::<Uuid,_>("id").ok(),
                "seq": r.try_get::<i64,_>("seq").ok(),
                "resource": r.try_get::<String,_>("resource").ok(),
                "object_id": r.try_get::<Option<Uuid>,_>("object_id").ok().flatten(),
                "expected_version": r.try_get::<Option<i64>,_>("expected_version").ok().flatten(),
                "result_ref": r.try_get::<Option<String>,_>("result_ref").ok().flatten(),
                "state": r.try_get::<String,_>("state").ok(),
                "reason": reason.map(|x| provider::mask_sensitive(&x)),
            })
        })
        .collect();
    Ok(json!({
        "id": row.try_get::<Uuid,_>("id").ok(),
        "operation_id": row.try_get::<Uuid,_>("id").ok(),
        "tool_id": row.try_get::<Uuid,_>("tool_id").ok(),
        "tool_label": row.try_get::<Option<String>,_>("tool_code").ok().flatten(),
        "state": row.try_get::<String,_>("state").ok(),
        "approval_id": row.try_get::<Option<Uuid>,_>("approval_id").ok().flatten(),
        "confirmed_at": row.try_get::<Option<DateTime<Utc>>,_>("confirmed_at").ok().flatten(),
        "preview": preview,
        "row_version": row.try_get::<i64,_>("row_version").ok(),
        "items": item_json,
    }))
}

pub async fn quota_warnings(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    query: &HashMap<String, String>,
    now: DateTime<Utc>,
) -> AppResult<Value> {
    access::authorize_ai(pool, req_id, principal, "api.12.088", now).await?;
    let scope = query.get("scope_key").cloned().unwrap_or_default();
    let rows = sqlx::query(
        "SELECT id, scope_key, unit, cap, used, reserved, warn_ratio, starts_at, ends_at
         FROM ai_quota WHERE ($1 = '' OR scope_key LIKE $1 || '%') AND starts_at <= $2 AND ends_at > $2
         ORDER BY id",
    )
    .bind(&scope)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let mut items = Vec::new();
    for r in rows {
        let cap: bigdecimal::BigDecimal = r.try_get("cap").map_err(db)?;
        let used: bigdecimal::BigDecimal = r.try_get("used").map_err(db)?;
        let reserved: bigdecimal::BigDecimal = r.try_get("reserved").map_err(db)?;
        let warn_ratio: bigdecimal::BigDecimal = r.try_get("warn_ratio").map_err(db)?;
        let total = used.clone() + reserved.clone();
        let remaining = &cap - &total;
        let ratio = if cap > 0 {
            (total.clone() / cap.clone()).with_scale_round(6, bigdecimal::RoundingMode::HalfUp)
        } else {
            bigdecimal::BigDecimal::from(0)
        };
        let warn_threshold = &cap * &warn_ratio;
        items.push(json!({
            "quota_id": r.try_get::<Uuid,_>("id").ok(),
            "scope_key": r.try_get::<String,_>("scope_key").ok(),
            "unit": r.try_get::<String,_>("unit").ok(),
            "cap": cap.to_string(),
            "used": used.to_string(),
            "reserved": reserved.to_string(),
            "remaining": remaining.to_string(),
            "ratio": ratio.to_string(),
            "warn_ratio": warn_ratio.to_string(),
            "warning": total >= warn_threshold,
            "exhausted": total >= cap,
            "starts_at": r.try_get::<DateTime<Utc>,_>("starts_at").ok(),
            "ends_at": r.try_get::<DateTime<Utc>,_>("ends_at").ok(),
        }));
    }
    Ok(json!({"items": items}))
}

pub async fn platform_start(_req: &ContextConversationReq) -> Value {
    json!({"platform_id": "00000000-0000-7000-8000-000000001201"})
}
