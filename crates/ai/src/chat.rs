use bigdecimal::BigDecimal;
use chrono::{DateTime, Duration, Utc};
use hope_core::{ApiError, AppResult, Principal};
use hope_iam::WriteCtx;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::access::{self, ConversationInfo};
use crate::defs;
use crate::models::ConversationActor;
use crate::models::*;
use crate::provider::{self, Route};
use crate::service::{check_version, db, err, parse_decimal};

fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

/// 统一错误码 12_ 前缀，避免不同入口传入 "024" / "12_024" 产生不一致。
fn c12(code: &str) -> String {
    if code.starts_with("12_") {
        code.to_string()
    } else {
        format!("12_{code}")
    }
}

struct AuditRec<'a> {
    action: &'a str,
    object_type: &'a str,
    object_id: Option<Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    reason: Option<&'a str>,
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    rec: AuditRec<'_>,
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

// ---------------------------------------------------------------------------
// 会话创建（013 / 018 / 023）
// ---------------------------------------------------------------------------
async fn resolve_channel(
    tx: &mut Transaction<'_, Postgres>,
    channel_id: Uuid,
    actor: &ConversationActor,
    now: DateTime<Utc>,
    code: &str,
) -> AppResult<(Uuid, String, Uuid, Uuid, Option<Uuid>, i64)> {
    let code = c12(code);
    let row = sqlx::query(
        "SELECT c.channel, c.site_id, c.enabled, c.starts_at, c.ends_at, c.retain_days, c.audience,
                c.version_id, v.agent_id, v.state AS vstate, a.active AS agent_active
         FROM ai_channel c JOIN ai_version v ON v.id = c.version_id JOIN ai_agent a ON a.id = v.agent_id
         WHERE c.id = $1",
    )
    .bind(channel_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(
            422,
            format!("{code}_AGENT_OFFLINE"),
            "渠道不存在或未开放",
        ));
    };
    let channel: String = row.try_get("channel").map_err(db)?;
    let site_id: Option<Uuid> = row.try_get("site_id").ok().flatten();
    let enabled: bool = row.try_get("enabled").map_err(db)?;
    let starts_at: DateTime<Utc> = row.try_get("starts_at").map_err(db)?;
    let ends_at: DateTime<Utc> = row.try_get("ends_at").map_err(db)?;
    let retain_days: i64 = row.try_get::<i32, _>("retain_days").map_err(db)? as i64;
    let audience: Value = row.try_get("audience").map_err(db)?;
    let version_id: Uuid = row.try_get("version_id").map_err(db)?;
    let agent_id: Uuid = row.try_get("agent_id").map_err(db)?;
    let vstate: String = row.try_get("vstate").map_err(db)?;
    let agent_active: bool = row.try_get("agent_active").map_err(db)?;
    if !enabled || vstate != "published" || !agent_active || now < starts_at || now >= ends_at {
        return Err(err(
            422,
            format!("{code}_AGENT_OFFLINE"),
            "智能体渠道未开放、已停用或不在投放时段",
        ));
    }
    if actor.realm == "public" && channel != "visitor" {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "渠道与身份域不匹配"));
    }
    if actor.realm == "portal" && channel != "portal" && channel != "visitor" {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "渠道与身份域不匹配"));
    }
    if actor.realm == "staff" && channel != "staff" {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "渠道与身份域不匹配"));
    }
    if actor.realm == "public" && site_id.is_some() && actor.site_id != site_id {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "站点不匹配"));
    }
    if actor.realm == "portal"
        && site_id.is_some()
        && actor.site_id.is_some_and(|s| s != site_id.unwrap())
    {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "站点不匹配"));
    }
    if actor.realm == "public" && audience.get("anonymous").and_then(Value::as_bool) == Some(false)
    {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "该入口要求登录身份"));
    }
    Ok((
        version_id,
        channel,
        agent_id,
        version_id,
        site_id,
        retain_days,
    ))
}

pub async fn create_conversation(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    actor: &ConversationActor,
    channel_id: Uuid,
    subject: Option<String>,
    code: &str,
) -> AppResult<Value> {
    let code = c12(code);
    let (version_id, _channel, _agent_id, _v2, site_id, retain_days) =
        resolve_channel(tx, channel_id, actor, ctx.now, &code).await?;
    if let Some(s) = &subject
        && s.chars().count() > 240
    {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "主题过长"));
    }
    let visitor_key = if actor.realm == "public" {
        Some(
            actor
                .visitor_key
                .clone()
                .unwrap_or_else(|| format!("ai-visitor-{}", Uuid::now_v7())),
        )
    } else {
        None
    };
    let subject_json = json!({"title": subject, "channel": _channel, "version_id": version_id});
    let purge_at = ctx.now + Duration::days(retain_days);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_conversation (channel_id, account_id, visitor_key, member_id, subject, state, opened_at, purge_at)
         VALUES ($1,$2,$3,$4,$5,'bot',$6,$7) RETURNING id",
    )
    .bind(channel_id)
    .bind(actor.account_id)
    .bind(&visitor_key)
    .bind(actor.member_id)
    .bind(subject_json)
    .bind(ctx.now)
    .bind(purge_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let _ = site_id;
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.conversation.create",
            object_type: "ai_conversation",
            object_id: Some(id),
            before: None,
            after: Some(json!({"state": "bot"})),
            reason: None,
        },
    )
    .await?;
    Ok(json!({"id": id, "state": "bot", "row_version": 1}))
}

// ---------------------------------------------------------------------------
// API-12-087 从业务记录开启智能会话
// ---------------------------------------------------------------------------
fn resource_columns(resource: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match resource {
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
        _ => return None,
    })
}

/// 与模块 02/03/04/05 规则种子对齐：资源为实际表名（如 `crm_customer`），
/// 动作 `read`/`list` 或 `*` 命中读权（通配资源 `*` 同样生效）。
async fn has_resource_read(
    tx: &mut Transaction<'_, Postgres>,
    principal: &Principal,
    resource: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules = hope_iam::load_rules_in(tx, principal.account_id, principal.member_id, now).await?;
    Ok(rules.iter().any(|r| {
        r.effect == hope_core::Effect::Allow
            && (r.resource == resource || r.resource == "*")
            && matches!(r.action.as_str(), "*" | "read" | "list")
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    }))
}

pub async fn create_context_conversation(
    pool: &PgPool,
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &ContextConversationReq,
) -> AppResult<Value> {
    let actor = access::actor_from_principal(ctx.principal);
    let (version_id, channel, _agent_id, _v2, _site, retain_days) =
        resolve_channel(tx, req.channel_id, &actor, ctx.now, "12_023").await?;
    if channel != "staff" {
        return Err(err(422, "12_023_CHAT_SCOPE", "上下文会话仅支持员工入口"));
    }
    if req.field_keys.is_empty() || req.field_keys.len() > 40 {
        return Err(err(403, "12_087_FIELD_DENIED", "字段不可传递"));
    }
    let Some((table, allowed)) = resource_columns(&req.resource) else {
        return Err(err(403, "12_087_FIELD_DENIED", "不支持的受控业务类型"));
    };
    for f in &req.field_keys {
        if !allowed.contains(&f.as_str()) {
            return Err(err(403, "12_087_FIELD_DENIED", "请求字段不在已发布映射内"));
        }
    }
    if !has_resource_read(tx, ctx.principal, table, ctx.now).await? {
        return Err(err(403, "12_087_FIELD_DENIED", "缺少原单读取权限"));
    }
    let sql = format!("SELECT row_version FROM {table} WHERE id = $1");
    let row = sqlx::query(&sql)
        .bind(req.object_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
    let Some(row) = row else {
        return Err(err(409, "12_087_SOURCE_CHANGED", "原单不存在或已变更"));
    };
    let current_ver: i64 = row.try_get("row_version").map_err(db)?;
    if current_ver != req.source_version {
        return Err(err(409, "12_087_SOURCE_CHANGED", "原单已变更"));
    }
    // 逐对象鉴权：按正式规则种子校验原单数据范围、站点/主体隔离与字段模式
    let target = match hope_iam::load_target(pool, table, req.object_id, ctx.now).await {
        Ok(t) => t,
        Err(e) if e.status == 404 => {
            return Err(err(409, "12_087_SOURCE_CHANGED", "原单不存在或已变更"));
        }
        Err(e) => return Err(e),
    };
    let decision =
        hope_iam::authorize(pool, ctx.principal, &target, table, "read", ctx.now).await?;
    if !decision.allowed {
        return Err(err(403, "12_087_FIELD_DENIED", "缺少原单读取权限"));
    }
    for f in &req.field_keys {
        if matches!(
            hope_core::field_mode(&decision.fields, f),
            Some("hidden" | "deny")
        ) {
            return Err(err(
                403,
                "12_087_FIELD_DENIED",
                "请求字段不可读取或禁止传递",
            ));
        }
    }
    let ref_snapshot = json!({
        "resource": req.resource,
        "object_id": req.object_id,
        "source_version": req.source_version,
        "field_keys": req.field_keys,
    });
    let subject = json!({
        "resource": req.resource,
        "object_id": req.object_id.to_string(),
        "source_version": req.source_version,
        "field_keys": req.field_keys,
        "snapshot": ref_snapshot,
        "data_class": "internal",
        "channel": "staff",
        "version_id": version_id,
    });
    let purge_at = ctx.now + Duration::days(retain_days);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_conversation (channel_id, account_id, visitor_key, member_id, subject, state, opened_at, purge_at)
         VALUES ($1,$2,NULL,NULL,$3,'bot',$4,$5) RETURNING id",
    )
    .bind(req.channel_id)
    .bind(ctx.principal.account_id)
    .bind(&subject)
    .bind(ctx.now)
    .bind(purge_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    // 每会话 U1 仅一条上下文创建事件，只存引用与字段清单，不落字段明文
    let event_snapshot = json!({
        "resource": req.resource,
        "object_id": req.object_id,
        "source_version": req.source_version,
        "field_keys": req.field_keys,
    });
    sqlx::query(
        "INSERT INTO sys_event (event_key, event_code, object_type, object_id, source_revision, occurred_at, recorded_at, request_id, snapshot)
         VALUES ($1,'ai.context.created','ai_conversation',$2,$3,$4,$4,$5,$6)
         ON CONFLICT (event_key) DO NOTHING",
    )
    .bind(format!("ai-context:{id}"))
    .bind(id)
    .bind(req.source_version)
    .bind(ctx.now)
    .bind(ctx.trace_key)
    .bind(&event_snapshot)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.context_conversation.create",
            object_type: "ai_conversation",
            object_id: Some(id),
            before: None,
            after: Some(json!({"resource": req.resource, "object_id": req.object_id, "source_version": req.source_version, "field_keys": req.field_keys})),
            reason: None,
        },
    )
    .await?;
    Ok(json!({"id": id, "field_keys": req.field_keys, "row_version": 1}))
}

// ---------------------------------------------------------------------------
// 外发许可实时检查
// ---------------------------------------------------------------------------
async fn egress_permitted(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    connection_id: Uuid,
    required_fields: &[String],
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rows = sqlx::query(
        "SELECT fields FROM ai_egress
         WHERE connection_id = $1 AND (version_id IS NULL OR version_id = $2)
           AND revoked_at IS NULL AND starts_at <= $3 AND ends_at > $3
         ORDER BY starts_at DESC",
    )
    .bind(connection_id)
    .bind(version_id)
    .bind(now)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for r in rows {
        let fields: Value = r.try_get("fields").map_err(db)?;
        let arr = fields.as_array().cloned().unwrap_or_default();
        if arr.is_empty() {
            continue;
        }
        let all_ok = required_fields.iter().all(|f| {
            arr.iter()
                .any(|x| x.as_str() == Some(f.as_str()) || x.as_str() == Some("*"))
        });
        if all_ok {
            return Ok(true);
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// 额度原子预占 / 核销 / 释放（used + reserved <= cap）
// ---------------------------------------------------------------------------
async fn quota_scopes(
    tx: &mut Transaction<'_, Postgres>,
    version_id: Uuid,
    channel_id: Uuid,
    actor: &ConversationActor,
) -> AppResult<Vec<String>> {
    let row = sqlx::query(
        "SELECT a.id, a.code, c.site_id FROM ai_channel c JOIN ai_version v ON v.id = c.version_id JOIN ai_agent a ON a.id = v.agent_id WHERE c.id = $1",
    )
    .bind(channel_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let mut keys = vec![
        format!("version:{version_id}"),
        format!("channel:{channel_id}"),
    ];
    if let Some(row) = row {
        let aid: Uuid = row.try_get("id").map_err(db)?;
        let code: String = row.try_get("code").map_err(db)?;
        let site: Option<Uuid> = row.try_get("site_id").ok().flatten();
        keys.push(format!("agent:{aid}"));
        keys.push(format!("agent:{code}"));
        if let Some(s) = site {
            keys.push(format!("site:{s}"));
        }
    }
    if let Some(acc) = actor.account_id {
        keys.push(format!("account:{acc}"));
    }
    if let Some(cust) = actor.customer_id {
        keys.push(format!("customer:{cust}"));
    }
    if let Some(s) = actor.site_id {
        keys.push(format!("site:{s}"));
    }
    Ok(keys)
}

async fn reserve_quota(
    tx: &mut Transaction<'_, Postgres>,
    scopes: &[String],
    call_id: Uuid,
    code: &str,
    now: DateTime<Utc>,
) -> AppResult<Vec<Uuid>> {
    if scopes.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(
        "SELECT id, cap, used, reserved, unit FROM ai_quota
         WHERE scope_key = ANY($1) AND starts_at <= $2 AND ends_at > $2
         ORDER BY id FOR UPDATE",
    )
    .bind(scopes)
    .bind(now)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut holds = Vec::new();
    for r in rows {
        let qid: Uuid = r.try_get("id").map_err(db)?;
        let cap: BigDecimal = r.try_get("cap").map_err(db)?;
        let used: BigDecimal = r.try_get("used").map_err(db)?;
        let reserved: BigDecimal = r.try_get("reserved").map_err(db)?;
        let unit: String = r.try_get("unit").map_err(db)?;
        let unit_step = BigDecimal::from(1);
        if used.clone() + reserved.clone() + unit_step.clone() > cap {
            let used_s = used.to_string();
            let cap_s = cap.to_string();
            let reserved_s = reserved.to_string();
            return Err(err(
                409,
                format!("{code}_BUDGET_EXHAUSTED"),
                format!(
                    "用量额度已耗尽，暂停自动应答（used={used_s}，reserved={reserved_s}，cap={cap_s}，unit={unit}）"
                ),
            )
            .with_details(json!({
                "quota": {
                    "used": used_s,
                    "cap": cap_s,
                    "reserved": reserved_s,
                    "unit": unit,
                }
            })));
        }
        sqlx::query(
            "UPDATE ai_quota SET reserved = reserved + 1, row_version = row_version + 1, updated_at = $2 WHERE id = $1",
        )
        .bind(qid)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let hid: Uuid = sqlx::query_scalar(
            "INSERT INTO ai_quota_hold (quota_id, call_id, reserved, charged, state) VALUES ($1,$2,1,NULL,'reserved') RETURNING id",
        )
        .bind(qid)
        .bind(call_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        holds.push(hid);
    }
    Ok(holds)
}

pub async fn settle_quota(
    tx: &mut Transaction<'_, Postgres>,
    holds: &[Uuid],
    charged: &BigDecimal,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let mut sorted = holds.to_vec();
    sorted.sort();
    for hid in sorted {
        let row =
            sqlx::query("SELECT quota_id, reserved FROM ai_quota_hold WHERE id = $1 FOR UPDATE")
                .bind(hid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        let Some(row) = row else { continue };
        let qid: Uuid = row.try_get("quota_id").map_err(db)?;
        let reserved: BigDecimal = row.try_get("reserved").map_err(db)?;
        sqlx::query("SELECT id FROM ai_quota WHERE id = $1 FOR UPDATE")
            .bind(qid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "UPDATE ai_quota SET reserved = reserved - $2, used = used + $3, row_version = row_version + 1, updated_at = $4 WHERE id = $1",
        )
        .bind(qid)
        .bind(&reserved)
        .bind(charged)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE ai_quota_hold SET state = 'settled', charged = $2, settled_at = $3, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
        )
        .bind(hid)
        .bind(charged)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    Ok(())
}

pub async fn release_quota(
    tx: &mut Transaction<'_, Postgres>,
    holds: &[Uuid],
    now: DateTime<Utc>,
) -> AppResult<()> {
    let mut sorted = holds.to_vec();
    sorted.sort();
    for hid in sorted {
        let row = sqlx::query(
            "SELECT quota_id, reserved, state FROM ai_quota_hold WHERE id = $1 FOR UPDATE",
        )
        .bind(hid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some(row) = row else { continue };
        let state: String = row.try_get("state").map_err(db)?;
        if state != "reserved" && state != "unknown" {
            continue;
        }
        let qid: Uuid = row.try_get("quota_id").map_err(db)?;
        let reserved: BigDecimal = row.try_get("reserved").map_err(db)?;
        sqlx::query("SELECT id FROM ai_quota WHERE id = $1 FOR UPDATE")
            .bind(qid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        sqlx::query(
            "UPDATE ai_quota SET reserved = reserved - $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
        )
        .bind(qid)
        .bind(&reserved)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "UPDATE ai_quota_hold SET state = 'released', settled_at = $2, row_version = row_version + 1, updated_at = $2 WHERE id = $1",
        )
        .bind(hid)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 发送消息（015 / 020 / 024）
// ---------------------------------------------------------------------------
pub struct SendInput<'a> {
    pub conversation_id: Uuid,
    pub actor: &'a ConversationActor,
    pub expected: i64,
    pub body: &'a str,
    pub file_ids: &'a [Uuid],
    pub code: &'a str,
}

pub async fn send_message(
    pool: &PgPool,
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    input: SendInput<'_>,
) -> AppResult<Value> {
    let SendInput {
        conversation_id,
        actor,
        expected,
        body,
        file_ids,
        code,
    } = input;
    let code = c12(code);
    let now = ctx.now;
    let row = sqlx::query(
        "SELECT c.channel_id, c.account_id, c.visitor_key, c.member_id, c.state, c.subject, c.row_version,
                ch.site_id, ch.version_id, v.state AS vstate, a.active AS agent_active
         FROM ai_conversation c
         JOIN ai_channel ch ON ch.id = c.channel_id
         JOIN ai_version v ON v.id = ch.version_id
         JOIN ai_agent a ON a.id = v.agent_id
         WHERE c.id = $1 FOR UPDATE OF c",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(
            422,
            format!("{code}_CHAT_SCOPE"),
            "会话不存在或无权访问",
        ));
    };
    let channel_id: Uuid = row.try_get("channel_id").map_err(db)?;
    let account_id: Option<Uuid> = row.try_get("account_id").ok().flatten();
    let visitor_key: Option<String> = row.try_get("visitor_key").ok().flatten();
    let member_id: Option<Uuid> = row.try_get("member_id").ok().flatten();
    let state: String = row.try_get("state").map_err(db)?;
    let subject: Option<Value> = row.try_get("subject").ok().flatten();
    let conv_ver: i64 = row.try_get("row_version").map_err(db)?;
    let site_id: Option<Uuid> = row.try_get("site_id").ok().flatten();
    let version_id: Uuid = row.try_get("version_id").map_err(db)?;
    let vstate: String = row.try_get("vstate").map_err(db)?;
    let agent_active: bool = row.try_get("agent_active").map_err(db)?;
    // 归属校验
    let own_ok = match actor.realm {
        "public" => {
            visitor_key.as_deref() == actor.visitor_key.as_deref()
                && actor.site_id.is_some()
                && site_id == actor.site_id
        }
        "portal" => {
            actor.account_id.is_some()
                && account_id == actor.account_id
                && actor.member_id.is_some()
                && (member_id.is_none() || member_id == actor.member_id)
        }
        _ => {
            actor.account_id.is_some()
                && account_id == actor.account_id
                && access::conversation_still_authorized(tx, ctx.principal, conversation_id, now)
                    .await?
        }
    };
    if !own_ok {
        return Err(err(
            422,
            format!("{code}_CHAT_SCOPE"),
            "会话无权访问或权限已失效",
        ));
    }
    if actor.realm == "portal"
        && access::customer_member_active(tx, ctx.principal, now)
            .await?
            .is_none()
    {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "客户成员资格已失效"));
    }
    check_version(expected, conv_ver)?;
    if state == "closed" {
        return Err(err(409, format!("{code}_CHAT_ENDED"), "会话已结束"));
    }
    let b = body.trim();
    if b.is_empty() || b.chars().count() > 8000 {
        return Err(err(
            422,
            format!("{code}_CHAT_SCOPE"),
            "消息正文必填且不超过 8000 字符",
        ));
    }
    if file_ids.len() > 5 {
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "附件数量超出上限"));
    }
    for fid in file_ids {
        let ready: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sys_file WHERE id = $1 AND status = 'ready')",
        )
        .bind(fid)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if !ready {
            return Err(err(422, format!("{code}_CHAT_SCOPE"), "附件不可用"));
        }
    }
    // G14 上下文：每轮重验来源版本、逐对象与字段权限，并实时读取受控字段（不落旧明文）
    let mut live_snapshot: Option<Value> = None;
    let resolved = subject.as_ref().and_then(|s| {
        let res = s.get("resource")?.as_str()?.to_string();
        let oid = Uuid::parse_str(s.get("object_id")?.as_str()?).ok()?;
        let sv = s.get("source_version")?.as_i64()?;
        let fk: Vec<String> = s
            .get("field_keys")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        Some((res, oid, sv, fk))
    });
    if let Some((res, oid, sv, fk)) = &resolved {
        if !access::conversation_still_authorized(tx, ctx.principal, conversation_id, now).await? {
            return Err(err(
                422,
                format!("{code}_CHAT_SCOPE"),
                "权限已收回，会话上下文失效",
            ));
        }
        let Some((table, allowed)) = resource_columns(res) else {
            return Err(err(422, format!("{code}_CHAT_SCOPE"), "上下文来源不受支持"));
        };
        if fk.is_empty() || fk.iter().any(|f| !allowed.contains(&f.as_str())) {
            return Err(err(403, format!("{code}_FIELD_DENIED"), "字段权限已失效"));
        }
        if !has_resource_read(tx, ctx.principal, table, now).await? {
            return Err(err(
                403,
                format!("{code}_FIELD_DENIED"),
                "原单读取权限已收回",
            ));
        }
        let cur_ver: Option<i64> =
            sqlx::query_scalar(&format!("SELECT row_version FROM {table} WHERE id = $1"))
                .bind(oid)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        let Some(cur_ver) = cur_ver else {
            return Err(err(
                422,
                format!("{code}_SOURCE_CHANGED"),
                "原单已不存在或版本变化，上下文已失效",
            ));
        };
        if cur_ver != *sv {
            return Err(err(
                422,
                format!("{code}_SOURCE_CHANGED"),
                "原单版本变化，上下文已失效",
            ));
        }
        let target = match hope_iam::load_target(pool, table, *oid, now).await {
            Ok(t) => t,
            Err(e) if e.status == 404 => {
                return Err(err(
                    422,
                    format!("{code}_SOURCE_CHANGED"),
                    "原单已不存在或版本变化，上下文已失效",
                ));
            }
            Err(e) => return Err(e),
        };
        let decision =
            hope_iam::authorize(pool, ctx.principal, &target, table, "read", now).await?;
        if !decision.allowed {
            return Err(err(
                403,
                format!("{code}_FIELD_DENIED"),
                "原单读取权限已收回",
            ));
        }
        let mut snap = serde_json::Map::new();
        for f in fk {
            let mode = hope_core::field_mode(&decision.fields, f);
            if matches!(mode, Some("hidden" | "deny")) {
                return Err(err(
                    403,
                    format!("{code}_FIELD_DENIED"),
                    "字段读取权限已收回",
                ));
            }
            if mode == Some("masked") {
                snap.insert(f.clone(), json!("***"));
            } else {
                let v: Option<String> =
                    sqlx::query_scalar(&format!("SELECT {f}::text FROM {table} WHERE id = $1"))
                        .bind(oid)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(db)?;
                snap.insert(f.clone(), json!(v));
            }
        }
        live_snapshot = Some(Value::Object(snap));
    }
    // 全局 fail-closed：真实供应方模式阻断所有需要模型调用的发送，且不新增 ai_call
    let handoff_waiting: bool = if state == "bot" {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM ai_handoff WHERE conversation_id = $1 AND ended_at IS NULL AND accepted_at IS NULL)",
        )
        .bind(conversation_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?
    } else {
        false
    };
    if state != "human" && !handoff_waiting && provider::real_provider_blocked() {
        return Err(err(
            503,
            "12_024_PROVIDER_BLOCKED",
            "真实模型供应方配置与密钥注入规范未提供，真实外发路径已阻断",
        ));
    }
    let next_seq: i64 = sqlx::query_scalar(
        "SELECT (COALESCE(MAX(seq), 0) + 1)::bigint FROM ai_message WHERE conversation_id = $1",
    )
    .bind(conversation_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let user_msg: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_message (conversation_id, seq, role, sender_id, body, state)
         VALUES ($1,$2,'user',$3,$4,'done') RETURNING id",
    )
    .bind(conversation_id)
    .bind(next_seq as i32)
    .bind(actor.account_id)
    .bind(b)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    // 人工接管中或待坐席受理（无坐席留言回退）：仅留存消息，不调用模型、不预占额度
    if state == "human" || handoff_waiting {
        let new_ver: i64 = sqlx::query_scalar(
            "UPDATE ai_conversation SET row_version = row_version + 1, updated_at = $2 WHERE id = $1 RETURNING row_version",
        )
        .bind(conversation_id)
        .bind(now)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        return Ok(
            json!({"message_id": user_msg, "seq": next_seq, "state": "done", "row_version": new_ver}),
        );
    }
    if !agent_active || vstate != "published" {
        return Err(err(422, format!("{code}_AGENT_OFFLINE"), "智能体已下线"));
    }
    let ver = sqlx::query(
        "SELECT instructions, primary_id, fallback_id, policy FROM ai_version WHERE id = $1",
    )
    .bind(version_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(ver) = ver else {
        return Err(err(422, format!("{code}_AGENT_OFFLINE"), "版本不存在"));
    };
    let instructions: String = ver.try_get("instructions").map_err(db)?;
    let primary_id: Uuid = ver.try_get("primary_id").map_err(db)?;
    let fallback_id: Option<Uuid> = ver.try_get("fallback_id").ok().flatten();
    let primary = sqlx::query(
        "SELECT m.local_only, m.enabled, m.timeout_ms, m.connection_id, c.active AS conn_active, c.expires_at
         FROM ai_model m JOIN sys_connection c ON c.id = m.connection_id WHERE m.id = $1",
    )
    .bind(primary_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(primary) = primary else {
        return Err(err(422, format!("{code}_AGENT_OFFLINE"), "主模型配置缺失"));
    };
    let primary_local: bool = primary.try_get("local_only").map_err(db)?;
    let primary_enabled: bool = primary.try_get("enabled").map_err(db)?;
    let conn_active: bool = primary.try_get("conn_active").map_err(db)?;
    let conn_exp: Option<DateTime<Utc>> = primary.try_get("expires_at").ok().flatten();
    let conn_id: Uuid = primary.try_get("connection_id").map_err(db)?;
    if !primary_enabled || !conn_active || conn_exp.is_some_and(|e| e <= now) {
        return Err(err(
            503,
            format!("{code}_MODEL_UNAVAILABLE"),
            "模型或连接不可用",
        ));
    }
    let mut fallback_local: Option<bool> = None;
    if let Some(fid) = fallback_id {
        let fb = sqlx::query("SELECT local_only, enabled FROM ai_model WHERE id = $1")
            .bind(fid)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        if let Some(fb) = fb {
            let fl: bool = fb.try_get("local_only").map_err(db)?;
            let fe: bool = fb.try_get("enabled").map_err(db)?;
            if fe {
                fallback_local = Some(fl);
            }
        }
    }
    let scopes = quota_scopes(tx, version_id, channel_id, actor).await?;
    // 先创建调用记录以获得额度占用外键
    let call_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_call (request_no, version_id, model_id, input_id, started_at, state)
         VALUES ($1,$2,$3,$4,$5,'running') RETURNING id",
    )
    .bind(format!("AI-{}", Uuid::now_v7()))
    .bind(version_id)
    .bind(primary_id)
    .bind(user_msg)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let holds = reserve_quota(tx, &scopes, call_id, &code, now).await?;
    let required_fields = resolved
        .as_ref()
        .map(|(_, _, _, fk)| fk.clone())
        .unwrap_or_else(|| vec!["public".to_string()]);
    let egress_ok = egress_permitted(tx, version_id, conn_id, &required_fields, now).await?;
    let prompt = build_prompt(&instructions, live_snapshot.as_ref(), b);
    let result = provider::generate(&prompt, primary_local, fallback_local, egress_ok);
    let (reply, route) = match result {
        Ok(r) => r,
        Err(e) => {
            // 释放额度并标记调用失败后返回错误（事务回滚由上层决定；此处显式释放防未知占用）
            release_quota(tx, &holds, now).await?;
            sqlx::query("UPDATE ai_call SET state = 'failed', error = $2, finished_at = $3, updated_at = $3 WHERE id = $1")
                .bind(call_id)
                .bind(format!("{e:?}"))
                .bind(now)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
            return Err(provider::provider_error_api(e));
        }
    };
    let assistant_msg: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_message (conversation_id, seq, role, sender_id, body, state)
         VALUES ($1,$2,'assistant',NULL,$3,'done') RETURNING id",
    )
    .bind(conversation_id)
    .bind((next_seq + 1) as i32)
    .bind(&reply.text)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    // 引用：仅绑定当前受众（员工/客户/访客）按站点/企业/时间窗仍有效可用的已核准知识片段
    let mut cited = false;
    if matches!(route, Route::Local | Route::External) {
        let chunks = match actor.realm {
            "staff" => sqlx::query(
                "SELECT c.id AS chunk_id, c.revision_id, r.title, c.heading, c.page
                 FROM ai_knowledge k
                 JOIN kb_space s ON s.id = k.space_id AND s.active
                 JOIN kb_entry e ON e.space_id = k.space_id AND e.deleted_at IS NULL AND e.state = 'active'
                 JOIN kb_revision r ON r.entry_id = e.id AND r.state = 'approved'
                   AND r.id = (SELECT r2.id FROM kb_revision r2 WHERE r2.entry_id = e.id AND r2.state = 'approved' ORDER BY r2.revision DESC LIMIT 1)
                 JOIN kb_chunk c ON c.revision_id = r.id AND c.index_state = 'ready'
                 LEFT JOIN kb_attachment a ON a.id = c.attachment_id
                 LEFT JOIN sys_file f ON f.id = a.file_id
                 WHERE k.version_id = $1
                   AND (c.attachment_id IS NULL OR (a.parse_state = 'verified' AND f.status = 'ready'))
                 ORDER BY r.updated_at DESC, c.id LIMIT 3",
            )
            .bind(version_id)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?,
            "public" => match actor.site_id {
                Some(site_id) => {
                    sqlx::query(
                        "SELECT c.id AS chunk_id, c.revision_id, r.title, c.heading, c.page
                         FROM ai_knowledge k
                         JOIN kb_space s ON s.id = k.space_id AND s.active AND s.kind = 'public'
                         JOIN kb_entry e ON e.space_id = k.space_id AND e.deleted_at IS NULL AND e.state = 'active'
                         JOIN kb_revision r ON r.entry_id = e.id AND r.state = 'approved'
                           AND r.id = (SELECT r2.id FROM kb_revision r2 WHERE r2.entry_id = e.id AND r2.state = 'approved' ORDER BY r2.revision DESC LIMIT 1)
                         JOIN kb_publication p ON p.revision_id = r.id
                           AND p.state = 'active' AND p.revoked_at IS NULL
                           AND p.site_id = $2 AND p.customer_id IS NULL AND p.project_id IS NULL
                           AND p.starts_at <= $3 AND (p.ends_at IS NULL OR p.ends_at > $3)
                         JOIN kb_chunk c ON c.revision_id = r.id AND c.index_state = 'ready'
                         LEFT JOIN kb_attachment a ON a.id = c.attachment_id
                         LEFT JOIN sys_file f ON f.id = a.file_id
                         WHERE k.version_id = $1
                           AND (c.attachment_id IS NULL OR (a.parse_state = 'verified' AND f.status = 'ready'))
                         ORDER BY r.updated_at DESC, c.id LIMIT 3",
                    )
                    .bind(version_id)
                    .bind(site_id)
                    .bind(now)
                    .fetch_all(&mut **tx)
                    .await
                    .map_err(db)?
                }
                None => Vec::new(),
            },
            "portal" => match actor.customer_id {
                Some(customer_id) => {
                    sqlx::query(
                        "SELECT c.id AS chunk_id, c.revision_id, r.title, c.heading, c.page
                         FROM ai_knowledge k
                         JOIN kb_space s ON s.id = k.space_id AND s.active AND s.kind IN ('public','customer')
                         JOIN kb_entry e ON e.space_id = k.space_id AND e.deleted_at IS NULL AND e.state = 'active'
                         JOIN kb_revision r ON r.entry_id = e.id AND r.state = 'approved'
                           AND r.id = (SELECT r2.id FROM kb_revision r2 WHERE r2.entry_id = e.id AND r2.state = 'approved' ORDER BY r2.revision DESC LIMIT 1)
                         JOIN kb_publication p ON p.revision_id = r.id
                           AND p.state = 'active' AND p.revoked_at IS NULL AND p.project_id IS NULL
                           AND p.starts_at <= $4 AND (p.ends_at IS NULL OR p.ends_at > $4)
                           AND (
                                (p.customer_id = $2 AND p.site_id IS NULL)
                                OR (p.customer_id = $2 AND ($3::uuid IS NULL OR p.site_id = $3))
                                OR (p.customer_id IS NULL AND p.site_id = $3 AND s.kind = 'public')
                           )
                         JOIN kb_chunk c ON c.revision_id = r.id AND c.index_state = 'ready'
                         LEFT JOIN kb_attachment a ON a.id = c.attachment_id
                         LEFT JOIN sys_file f ON f.id = a.file_id
                         WHERE k.version_id = $1
                           AND (c.attachment_id IS NULL OR (a.parse_state = 'verified' AND f.status = 'ready'))
                         ORDER BY r.updated_at DESC, c.id LIMIT 3",
                    )
                    .bind(version_id)
                    .bind(customer_id)
                    .bind(actor.site_id)
                    .bind(now)
                    .fetch_all(&mut **tx)
                    .await
                    .map_err(db)?
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        for (idx, ch) in chunks.iter().enumerate() {
            let chunk_id: Uuid = ch.try_get("chunk_id").map_err(db)?;
            let title: String = ch.try_get("title").unwrap_or_else(|_| "知识".into());
            let heading: Option<String> = ch.try_get("heading").ok().flatten();
            let page: Option<String> = ch.try_get("page").ok().flatten();
            let locator = heading.or(page).unwrap_or_else(|| title.clone());
            let locator = if locator.chars().count() > 200 {
                locator.chars().take(200).collect()
            } else {
                locator
            };
            sqlx::query(
                "INSERT INTO ai_citation (call_id, seq, chunk_id, label, locator) VALUES ($1,$2,$3,$4,$5)",
            )
            .bind(call_id)
            .bind((idx + 1) as i32)
            .bind(chunk_id)
            .bind(title.chars().take(240).collect::<String>())
            .bind(locator)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            cited = true;
        }
    }
    let _ = cited;
    let charged = BigDecimal::from(1);
    settle_quota(tx, &holds, &charged, now).await?;
    sqlx::query(
        "UPDATE ai_call SET output_id = $2, input_tokens = $3, output_tokens = $4, estimated_fee = 0, actual_fee = 0, currency = 'CNY', state = 'done', finished_at = $5, updated_at = $5 WHERE id = $1",
    )
    .bind(call_id)
    .bind(assistant_msg)
    .bind(reply.input_tokens)
    .bind(reply.output_tokens)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_conversation SET row_version = row_version + 1, updated_at = $2 WHERE id = $1 RETURNING row_version",
    )
    .bind(conversation_id)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    Ok(json!({
        "message_id": assistant_msg,
        "seq": next_seq + 1,
        "state": "done",
        "row_version": new_ver,
        "route": format!("{route:?}").to_lowercase(),
    }))
}

fn build_prompt(instructions: &str, snapshot: Option<&Value>, body: &str) -> String {
    let mut p = String::new();
    p.push_str(instructions);
    p.push('\n');
    if let Some(snapshot) = snapshot {
        p.push_str("上下文快照：");
        p.push_str(&serde_json::to_string(snapshot).unwrap_or_default());
        p.push('\n');
    }
    p.push_str("用户：");
    p.push_str(body);
    p
}

// ---------------------------------------------------------------------------
// 人工接管、坐席发言
// ---------------------------------------------------------------------------
async fn own_conv_for_update(
    tx: &mut Transaction<'_, Postgres>,
    actor: &ConversationActor,
    conversation_id: Uuid,
    now: DateTime<Utc>,
    code: &str,
) -> AppResult<ConversationInfo> {
    let code = c12(code);
    let row = sqlx::query(
        "SELECT channel_id, account_id, visitor_key, member_id, state, row_version,
                (SELECT site_id FROM ai_channel WHERE id = ai_conversation.channel_id) AS site_id
         FROM ai_conversation WHERE id = $1 FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(
            422,
            format!("{code}_CHAT_SCOPE"),
            "会话不存在或无权访问",
        ));
    };
    let info = ConversationInfo {
        id: conversation_id,
        channel_id: row.try_get("channel_id").map_err(db)?,
        account_id: row.try_get("account_id").ok().flatten(),
        visitor_key: row.try_get("visitor_key").ok().flatten(),
        member_id: row.try_get("member_id").ok().flatten(),
        state: row.try_get("state").map_err(db)?,
        site_id: row.try_get("site_id").ok().flatten(),
        row_version: row.try_get("row_version").map_err(db)?,
        last_seq: 0,
    };
    let ok = match actor.realm {
        "public" => {
            info.visitor_key.as_deref() == actor.visitor_key.as_deref()
                && actor.site_id.is_some()
                && info.site_id == actor.site_id
        }
        "portal" => {
            actor.account_id.is_some()
                && info.account_id == actor.account_id
                && actor.member_id.is_some()
                && (info.member_id.is_none() || info.member_id == actor.member_id)
        }
        _ => actor.account_id.is_some() && info.account_id == actor.account_id,
    };
    if !ok {
        let _ = now;
        return Err(err(422, format!("{code}_CHAT_SCOPE"), "会话无权访问"));
    }
    Ok(info)
}

pub async fn request_handoff(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    actor: &ConversationActor,
    conversation_id: Uuid,
    reason: &str,
    code: &str,
) -> AppResult<Value> {
    let code = c12(code);
    if reason.trim().is_empty() || reason.chars().count() > 300 {
        return Err(err(
            422,
            format!("{code}_CHAT_SCOPE"),
            "接管原因必填且不超过 300 字符",
        ));
    }
    let conv = own_conv_for_update(tx, actor, conversation_id, ctx.now, &code).await?;
    if conv.state == "closed" {
        return Err(err(409, format!("{code}_CHAT_ENDED"), "会话已结束"));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_handoff WHERE conversation_id = $1 AND ended_at IS NULL)",
    )
    .bind(conversation_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if exists {
        return Err(err(
            409,
            format!("{code}_HANDOFF_EXISTS"),
            "已存在进行中的接管",
        ));
    }
    let hid: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_handoff (conversation_id, reason) VALUES ($1,$2) RETURNING id",
    )
    .bind(conversation_id)
    .bind(reason.trim())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    // 仅创建待受理接管记录；会话保持原状态，待 010 坐席受理后才进入 human
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.handoff.request",
            object_type: "ai_handoff",
            object_id: Some(hid),
            before: Some(json!({"state": conv.state})),
            after: Some(json!({"state": "waiting", "fallback": "leave_message"})),
            reason: Some(reason),
        },
    )
    .await?;
    Ok(json!({
        "handoff_id": hid,
        "conversation_id": conversation_id,
        "state": "waiting",
        "fallback": "leave_message"
    }))
}

pub async fn accept_handoff(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    handoff_id: Uuid,
    expected: i64,
) -> AppResult<Value> {
    let Some(emp) = ctx.principal.employee_id else {
        return Err(ApiError::forbidden("需要员工身份"));
    };
    let row = sqlx::query(
        "SELECT conversation_id, employee_id, accepted_at, ended_at, row_version FROM ai_handoff WHERE id = $1 FOR UPDATE",
    )
    .bind(handoff_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_010_HANDOFF_TAKEN", "接管不存在或不可见"));
    };
    let conversation_id: Uuid = row.try_get("conversation_id").map_err(db)?;
    let cur_emp: Option<Uuid> = row.try_get("employee_id").ok().flatten();
    let accepted_at: Option<DateTime<Utc>> = row.try_get("accepted_at").ok().flatten();
    let ended_at: Option<DateTime<Utc>> = row.try_get("ended_at").ok().flatten();
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    if ended_at.is_some() {
        return Err(err(409, "12_010_HANDOFF_TAKEN", "接管已结束"));
    }
    if let Some(e) = cur_emp
        && e != emp
    {
        return Err(err(409, "12_010_HANDOFF_TAKEN", "接管已被其他坐席接单"));
    }
    // 统一 claim_handoff：原会话必须处于待接管/人工态
    let conv_state: String =
        sqlx::query_scalar("SELECT state FROM ai_conversation WHERE id = $1 FOR UPDATE")
            .bind(conversation_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    if conv_state != "human" && conv_state != "bot" {
        return Err(err(409, "12_010_HANDOFF_TAKEN", "会话已结束"));
    }
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_handoff SET employee_id = $2, accepted_at = COALESCE(accepted_at, $3), row_version = row_version + 1, updated_at = $3 WHERE id = $1 RETURNING row_version",
    )
    .bind(handoff_id)
    .bind(emp)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if conv_state != "human" {
        sqlx::query(
            "UPDATE ai_conversation SET state = 'human', row_version = row_version + 1, updated_at = $2 WHERE id = $1",
        )
        .bind(conversation_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    let accepted = accepted_at.unwrap_or(ctx.now);
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.handoff.accept",
            object_type: "ai_handoff",
            object_id: Some(handoff_id),
            before: Some(json!({"employee_id": cur_emp})),
            after: Some(json!({"employee_id": emp, "action_code": "sm1218-1-a01"})),
            reason: None,
        },
    )
    .await?;
    Ok(json!({
        "handoff_id": handoff_id,
        "conversation_id": conversation_id,
        "employee_id": emp,
        "accepted_at": accepted,
        "row_version": new_ver
    }))
}

pub async fn action_conversation(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    conversation_id: Uuid,
    expected: i64,
    action: &str,
    reason: &str,
) -> AppResult<Value> {
    if reason.trim().is_empty() || reason.chars().count() > 500 {
        return Err(err(422, "12_047_STATE", "原因必填且不超过 500 字符"));
    }
    let Some(emp) = ctx.principal.employee_id else {
        return Err(ApiError::forbidden("需要员工身份"));
    };
    let row = sqlx::query(
        "SELECT state, row_version, channel_id FROM ai_conversation WHERE id = $1 FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_047_STATE", "会话不存在或不可见"));
    };
    let state: String = row.try_get("state").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    let channel_id: Uuid = row.try_get("channel_id").map_err(db)?;
    check_version(expected, ver)?;
    let (to, code_change) = match action {
        "sm1209-1-a01" => {
            if state != "bot" {
                return Err(err(422, "12_047_STATE", "会话不在机器人状态，不能接管"));
            }
            let h = sqlx::query(
                "SELECT id, employee_id, accepted_at FROM ai_handoff WHERE conversation_id = $1 AND ended_at IS NULL ORDER BY created_at LIMIT 1 FOR UPDATE",
            )
            .bind(conversation_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            let Some(h) = h else {
                return Err(err(409, "12_047_GUARD", "缺少有效接管申请记录"));
            };
            let hid: Uuid = h.try_get("id").map_err(db)?;
            let cur_emp: Option<Uuid> = h.try_get("employee_id").ok().flatten();
            let accepted_at: Option<DateTime<Utc>> = h.try_get("accepted_at").ok().flatten();
            if let Some(e) = cur_emp
                && e != emp
            {
                return Err(err(409, "12_047_GUARD", "接管已被其他坐席认领"));
            }
            sqlx::query(
                "UPDATE ai_handoff SET employee_id = $2, accepted_at = COALESCE(accepted_at, $3), row_version = row_version + 1, updated_at = $3 WHERE id = $1",
            )
            .bind(hid)
            .bind(emp)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            let _ = accepted_at;
            ("human", "12_047")
        }
        "sm1209-1-a02" => {
            if state != "human" {
                return Err(err(422, "12_048_STATE", "会话不在人工接管状态"));
            }
            let live_ok: Option<bool> = sqlx::query_scalar(
                "SELECT (c.enabled AND c.starts_at <= $2 AND c.ends_at > $2 AND v.state = 'published' AND a.active)
                 FROM ai_channel c JOIN ai_version v ON v.id = c.version_id JOIN ai_agent a ON a.id = v.agent_id
                 WHERE c.id = $1",
            )
            .bind(channel_id)
            .bind(ctx.now)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            if live_ok != Some(true) {
                return Err(err(
                    409,
                    "12_048_GUARD",
                    "渠道或智能体已关闭，不能交回机器人",
                ));
            }
            let active: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM ai_handoff WHERE conversation_id = $1 AND employee_id = $2 AND accepted_at IS NOT NULL AND ended_at IS NULL FOR UPDATE",
            )
            .bind(conversation_id)
            .bind(emp)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            let Some(hid) = active else {
                return Err(err(409, "12_048_GUARD", "仅本人有效接管可交回机器人"));
            };
            sqlx::query(
                "UPDATE ai_handoff SET ended_at = $2, row_version = row_version + 1, updated_at = $2 WHERE id = $1",
            )
            .bind(hid)
            .bind(ctx.now)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
            ("bot", "12_048")
        }
        _ => return Err(err(422, "12_047_STATE", "不支持的动作")),
    };
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_conversation SET state = $1, row_version = row_version + 1, updated_at = $2 WHERE id = $3 RETURNING row_version",
    )
    .bind(to)
    .bind(ctx.now)
    .bind(conversation_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let _ = channel_id;
    let hist = audit(
        tx,
        ctx,
        AuditRec {
            action: if action == "sm1209-1-a01" {
                "ai.conversation.claim"
            } else {
                "ai.conversation.return"
            },
            object_type: "ai_conversation",
            object_id: Some(conversation_id),
            before: Some(json!({"state": state})),
            after: Some(json!({"state": to, "action_code": action})),
            reason: Some(reason),
        },
    )
    .await?;
    let _ = code_change;
    Ok(
        json!({"id": conversation_id, "state": to, "row_version": new_ver, "action_code": action, "history_id": hist}),
    )
}

pub async fn staff_reply(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    conversation_id: Uuid,
    expected: i64,
    req: &StaffReplyReq,
) -> AppResult<Value> {
    let Some(emp) = ctx.principal.employee_id else {
        return Err(ApiError::forbidden("需要员工身份"));
    };
    let row =
        sqlx::query("SELECT state, row_version FROM ai_conversation WHERE id = $1 FOR UPDATE")
            .bind(conversation_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_086_HANDOFF_ENDED", "会话不存在或不可见"));
    };
    let state: String = row.try_get("state").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    if state != "human" {
        return Err(err(409, "12_086_HANDOFF_ENDED", "会话不在人工接管状态"));
    }
    let handoff_ok: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_handoff WHERE id = $1 AND conversation_id = $2 AND employee_id = $3 AND accepted_at IS NOT NULL AND ended_at IS NULL)",
    )
    .bind(req.handoff_id)
    .bind(conversation_id)
    .bind(emp)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !handoff_ok {
        return Err(err(409, "12_086_HANDOFF_ENDED", "接管已失效或不属于本人"));
    }
    let body = req.body.trim();
    if body.is_empty() || body.chars().count() > 4000 {
        return Err(err(422, "12_086_EMPTY_REPLY", "正文为空或超长"));
    }
    let seq: i64 = sqlx::query_scalar(
        "SELECT (COALESCE(MAX(seq), 0) + 1)::bigint FROM ai_message WHERE conversation_id = $1",
    )
    .bind(conversation_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let msg_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_message (conversation_id, seq, role, sender_id, body, state)
         VALUES ($1,$2,'staff',$3,$4,'done') RETURNING id",
    )
    .bind(conversation_id)
    .bind(seq as i32)
    .bind(ctx.principal.account_id)
    .bind(body)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_conversation SET row_version = row_version + 1, updated_at = $2 WHERE id = $1 RETURNING row_version",
    )
    .bind(conversation_id)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    // 镜像事件：同一消息仅落一次（引用与序号，不复制正文）
    let event_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_event (event_key, event_code, object_type, object_id, source_revision, occurred_at, recorded_at, request_id, snapshot)
         VALUES ($1,'ai.staff_reply','ai_message',$2,$3,$4,$4,$5,$6)
         ON CONFLICT (event_key) DO UPDATE SET updated_at = sys_event.updated_at
         RETURNING id",
    )
    .bind(format!("ai-staff-reply:{msg_id}"))
    .bind(msg_id)
    .bind(seq)
    .bind(ctx.now)
    .bind(ctx.trace_key)
    .bind(json!({"conversation_id": conversation_id, "message_id": msg_id, "seq": seq}))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "INSERT INTO sys_consume (event_id, consumer, result, target_id, completed_at) VALUES ($1,'cms_chat_mirror','done',$2,$3)
         ON CONFLICT (consumer, event_id) DO NOTHING",
    )
    .bind(event_id)
    .bind(msg_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(json!({"id": msg_id, "seq": seq, "state": "done", "row_version": new_ver}))
}

// ---------------------------------------------------------------------------
// API-12-011 公开咨询转记录 / API-12-012 客户中心确认转工单
// ---------------------------------------------------------------------------
pub async fn create_inquiry(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    actor: &ConversationActor,
    conversation_id: Uuid,
    req: &InquiryReq,
) -> AppResult<Value> {
    if !req.consent {
        return Err(err(
            422,
            "12_011_CONSENT_REQUIRED",
            "须取得用户同意后才能提交咨询",
        ));
    }
    let contact = req.contact.trim();
    if contact.is_empty() || contact.chars().count() > 120 {
        return Err(err(
            422,
            "12_011_CONSENT_REQUIRED",
            "联系方式必填且不超过 120 字符",
        ));
    }
    let conv = own_conv_for_update(tx, actor, conversation_id, ctx.now, "12_011").await?;
    let site_id = conv
        .site_id
        .ok_or_else(|| err(422, "12_011_CONSENT_REQUIRED", "会话站点缺失"))?;
    let masked = provider::mask_sensitive(contact);
    let submission_id: Uuid = sqlx::query_scalar(
        "INSERT INTO cms_submission (site_id, source, request_key, payload, attribution, consent_at, submitted_at, process_state)
         VALUES ($1,'ai',$2,$3,'{}'::jsonb,$4,$4,'pending') RETURNING id",
    )
    .bind(site_id)
    .bind(format!("ai-inquiry:{}:{}", conversation_id, Uuid::now_v7()))
    .bind(json!({"contact_masked": masked, "instant": true, "conversation_id": conversation_id}))
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "UPDATE ai_handoff SET submission_id = $2, updated_at = $3 WHERE conversation_id = $1 AND ended_at IS NULL",
    )
    .bind(conversation_id)
    .bind(submission_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.inquiry.create",
            object_type: "cms_submission",
            object_id: Some(submission_id),
            before: None,
            after: Some(json!({"instant": true})),
            reason: None,
        },
    )
    .await?;
    Ok(json!({"submission_id": submission_id, "instant": true}))
}

pub async fn create_ticket_from_chat(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    conversation_id: Uuid,
    req: &TicketReq,
) -> AppResult<Value> {
    if !req.confirmed {
        return Err(err(409, "12_012_TICKET_CONFIRM", "须由客户确认后创建工单"));
    }
    if req.title.trim().is_empty()
        || req.title.chars().count() > 160
        || req.summary.trim().is_empty()
        || req.summary.chars().count() > 2000
    {
        return Err(err(
            422,
            "12_012_TICKET_CONFIRM",
            "标题不超过 160 字符、摘要不超过 2000 字符",
        ));
    }
    let row = sqlx::query(
        "SELECT c.account_id, c.member_id, c.subject FROM ai_conversation c WHERE c.id = $1 FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_012_TICKET_CONFIRM", "会话不存在或不可见"));
    };
    let account_id: Option<Uuid> = row.try_get("account_id").ok().flatten();
    let member_id: Option<Uuid> = row.try_get("member_id").ok().flatten();
    let Some(account_id) = account_id else {
        return Err(err(
            422,
            "12_012_TICKET_CONFIRM",
            "匿名会话不得创建业务工单",
        ));
    };
    let Some(member_id) = member_id else {
        return Err(err(422, "12_012_TICKET_CONFIRM", "非客户成员不得创建工单"));
    };
    if ctx.principal.account_id != account_id {
        return Err(err(422, "12_012_TICKET_CONFIRM", "会话归属不匹配"));
    }
    if access::customer_member_active(tx, ctx.principal, ctx.now)
        .await?
        .is_none()
    {
        return Err(err(422, "12_012_TICKET_CONFIRM", "客户成员资格已失效"));
    }
    let customer_id = ctx
        .principal
        .customer_id
        .ok_or_else(|| err(422, "12_012_TICKET_CONFIRM", "未绑定客户企业"))?;
    let category: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM svc_category ORDER BY created_at LIMIT 1")
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some(category_id) = category else {
        return Err(err(
            422,
            "12_012_TICKET_CONFIRM",
            "工单分类未配置，暂不可创建",
        ));
    };
    let ticket_no = format!("AI-T{}", Uuid::now_v7().simple());
    let ticket_id: Uuid = sqlx::query_scalar(
        "INSERT INTO svc_ticket (ticket_no, request_key, customer_id, submitter_id, site_id, channel, category_id, title, details, urgency, priority, submitted_at, status)
         VALUES ($1,$2,$3,$4,NULL,'ai',$5,$6,$7,'normal','P3',$8,'new') RETURNING id",
    )
    .bind(&ticket_no)
    .bind(format!("ai-ticket:{conversation_id}"))
    .bind(customer_id)
    .bind(account_id)
    .bind(category_id)
    .bind(req.title.trim())
    .bind(req.summary.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let _ = member_id;
    sqlx::query(
        "UPDATE ai_handoff SET ticket_id = $2, updated_at = $3 WHERE conversation_id = $1 AND ended_at IS NULL",
    )
    .bind(conversation_id)
    .bind(ticket_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.ticket.create",
            object_type: "svc_ticket",
            object_id: Some(ticket_id),
            before: None,
            after: Some(json!({"confirmed": true})),
            reason: None,
        },
    )
    .await?;
    Ok(json!({"ticket_id": ticket_id, "ticket_no": ticket_no}))
}

// ---------------------------------------------------------------------------
// 回答评价（016 / 021 / 026）与质检办结（049）
// ---------------------------------------------------------------------------
fn parse_rating(v: &Value, code: &str) -> AppResult<(i32, String)> {
    let (n, s) = if let Some(i) = v.as_i64() {
        (i, i.to_string())
    } else if let Some(s) = v.as_str() {
        let low = s.trim().to_ascii_lowercase();
        let n = match low.as_str() {
            "up" | "good" | "helpful" | "satisfied" | "thumbs_up" => 5,
            "neutral" | "ok" => 3,
            "down" | "bad" | "unhelpful" | "unsatisfied" | "thumbs_down" => 1,
            _ => low
                .parse::<i64>()
                .map_err(|_| err(422, format!("{code}_RATING_INVALID"), "评价取值非法"))?,
        };
        if low.chars().count() > 20 {
            return Err(err(422, format!("{code}_RATING_INVALID"), "评价文本过长"));
        }
        (n, low)
    } else {
        return Err(err(422, format!("{code}_RATING_INVALID"), "评价取值非法"));
    };
    if !(1..=5).contains(&n) {
        return Err(err(422, format!("{code}_RATING_INVALID"), "评分须在 1-5"));
    }
    Ok((n as i32, s))
}

pub async fn create_feedback(
    tx: &mut Transaction<'_, Postgres>,
    _ctx: &WriteCtx<'_>,
    actor: &ConversationActor,
    conversation_id: Uuid,
    req: &FeedbackCreate,
    code: &str,
) -> AppResult<Value> {
    let code = c12(code);
    // 评价场景：消息不存在、非本人/跨站/跨会话一律按 ANSWER_INVALID 拒绝，不泄露他方消息存在性
    let conv_row = sqlx::query(
        "SELECT c.account_id, c.visitor_key, c.member_id, ch.site_id
         FROM ai_conversation c JOIN ai_channel ch ON ch.id = c.channel_id
         WHERE c.id = $1 FOR UPDATE OF c",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(conv_row) = conv_row else {
        return Err(err(
            422,
            format!("{code}_ANSWER_INVALID"),
            "回答不存在或不可评价",
        ));
    };
    let conv_account: Option<Uuid> = conv_row.try_get("account_id").ok().flatten();
    let conv_visitor: Option<String> = conv_row.try_get("visitor_key").ok().flatten();
    let conv_member: Option<Uuid> = conv_row.try_get("member_id").ok().flatten();
    let conv_site: Option<Uuid> = conv_row.try_get("site_id").ok().flatten();
    let owned = match actor.realm {
        "public" => {
            conv_visitor.as_deref() == actor.visitor_key.as_deref()
                && actor.site_id.is_some()
                && conv_site == actor.site_id
        }
        "portal" => {
            actor.account_id.is_some()
                && conv_account == actor.account_id
                && actor.member_id.is_some()
                && (conv_member.is_none() || conv_member == actor.member_id)
                && actor.site_id.is_none_or(|s| conv_site == Some(s))
        }
        _ => actor.account_id.is_some() && conv_account == actor.account_id,
    };
    if !owned {
        return Err(err(
            422,
            format!("{code}_ANSWER_INVALID"),
            "回答不存在或不可评价",
        ));
    }
    // message 必须属于该会话且为回答
    let msg: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT role, body FROM ai_message WHERE id = $1 AND conversation_id = $2")
            .bind(req.message_id)
            .bind(conversation_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let Some((role, body)) = msg else {
        return Err(err(
            422,
            format!("{code}_ANSWER_INVALID"),
            "回答不存在或不属于该会话",
        ));
    };
    if role != "assistant" && role != "staff" {
        return Err(err(
            422,
            format!("{code}_ANSWER_INVALID"),
            "仅可评价智能体或坐席回答",
        ));
    }
    if body.as_deref().map(str::trim).unwrap_or("").is_empty() {
        return Err(err(
            422,
            format!("{code}_ANSWER_INVALID"),
            "回答已清理，不可评价",
        ));
    }
    let (rating, rating_text) = parse_rating(&req.rating, &code)?;
    if let Some(d) = &req.detail
        && d.chars().count() > 1000
    {
        return Err(err(
            422,
            format!("{code}_RATING_INVALID"),
            "评价详情不超过 1000 字符",
        ));
    }
    let dup: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ai_feedback WHERE message_id = $1)")
            .bind(req.message_id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    if dup {
        return Err(err(409, format!("{code}_DUPLICATE"), "该回答已评价"));
    }
    // 初始 owner 分派：当前 open 接管坐席（若有）
    let owner_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT employee_id FROM ai_handoff WHERE conversation_id = $1 AND ended_at IS NULL AND employee_id IS NOT NULL ORDER BY accepted_at DESC LIMIT 1",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let detail = req.detail.as_ref().map(|s| format!("{rating_text}:{s}"));
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_feedback (message_id, rating, detail, owner_id, state) VALUES ($1,$2,$3,$4,'open') RETURNING id",
    )
    .bind(req.message_id)
    .bind(rating)
    .bind(detail)
    .bind(owner_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    Ok(json!({"feedback_id": id}))
}

pub async fn process_feedback(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    feedback_id: Uuid,
    expected: i64,
    reason: &str,
) -> AppResult<Value> {
    if reason.trim().is_empty() || reason.chars().count() > 1000 {
        return Err(err(422, "12_049_STATE", "结论必填且不超过 1000 字符"));
    }
    let Some(emp) = ctx.principal.employee_id else {
        return Err(ApiError::forbidden("需要员工身份"));
    };
    let row = sqlx::query(
        "SELECT state, row_version, owner_id FROM ai_feedback WHERE id = $1 FOR UPDATE",
    )
    .bind(feedback_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_049_STATE", "评价不存在或不可见"));
    };
    let state: String = row.try_get("state").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    if state != "open" {
        return Err(err(422, "12_049_STATE", "评价已办结"));
    }
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_feedback SET state = 'done', owner_id = $2, conclusion = $3, row_version = row_version + 1, updated_at = $4 WHERE id = $1 RETURNING row_version",
    )
    .bind(feedback_id)
    .bind(emp)
    .bind(reason.trim())
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.feedback.done",
            object_type: "ai_feedback",
            object_id: Some(feedback_id),
            before: Some(json!({"state": state})),
            after: Some(json!({"state": "done", "action_code": "sm1219-1-a01"})),
            reason: Some(reason),
        },
    )
    .await?;
    Ok(
        json!({"id": feedback_id, "state": "done", "owner_id": emp, "row_version": new_ver, "action_code": "sm1219-1-a01", "history_id": hist}),
    )
}

// ---------------------------------------------------------------------------
// 工具操作：007 预览 / 008 确认 / 009 重试预览（SM1214）
// ---------------------------------------------------------------------------
struct TargetSpec {
    resource: &'static str,
    table: &'static str,
    column: &'static str,
}

fn target_spec(resource: &str, method: &str) -> Option<TargetSpec> {
    let res = if !resource.is_empty() {
        resource.to_string()
    } else if method.starts_with("crm.opportunity") {
        "crm_opportunity".to_string()
    } else if method.starts_with("crm.contact") {
        "crm_contact".to_string()
    } else if method.starts_with("crm.intent") {
        "crm_intent".to_string()
    } else {
        String::new()
    };
    match res.as_str() {
        "crm_opportunity" => Some(TargetSpec {
            resource: "crm_opportunity",
            table: "crm_opportunity",
            column: "remark",
        }),
        "crm_contact" => Some(TargetSpec {
            resource: "crm_contact",
            table: "crm_contact",
            column: "note",
        }),
        "crm_intent" => Some(TargetSpec {
            resource: "crm_intent",
            table: "crm_intent",
            column: "note",
        }),
        _ => None,
    }
}

fn parse_uuid_value(v: &Value) -> Option<Uuid> {
    v.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

/// 逐对象鉴权（模块 02/03 正式规则种子）：校验 update/read 数据范围与字段模式；
/// 返回目标字段是否为 masked（写回时只落掩码值）。hidden/deny 直接拒绝。
async fn check_target_perm(
    pool: &PgPool,
    principal: &Principal,
    table: &str,
    column: &str,
    oid: Uuid,
    now: DateTime<Utc>,
    fail_code: &str,
) -> AppResult<bool> {
    let target = match hope_iam::load_target(pool, table, oid, now).await {
        Ok(t) => t,
        Err(e) if e.status == 404 => {
            return Err(err(422, fail_code, "目标原单不存在或不在授权范围"));
        }
        Err(e) => return Err(e),
    };
    let upd = hope_iam::authorize(pool, principal, &target, table, "update", now).await?;
    let read = hope_iam::authorize(pool, principal, &target, table, "read", now).await?;
    if !upd.allowed || !read.allowed {
        return Err(err(422, fail_code, "目标原单不在当前账号授权范围"));
    }
    let mu = hope_core::field_mode(&upd.fields, column);
    let mr = hope_core::field_mode(&read.fields, column);
    if matches!(mu, Some("hidden" | "deny")) || matches!(mr, Some("hidden" | "deny")) {
        return Err(err(422, fail_code, "目标字段禁止读取或写入"));
    }
    Ok(mu == Some("masked") || mr == Some("masked"))
}

pub async fn preview_operation(
    pool: &PgPool,
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    req: &PreviewReq,
) -> AppResult<Value> {
    let call: Option<(Uuid,)> = sqlx::query_as(
        "SELECT k.id FROM ai_call k
         JOIN ai_message m ON m.id = k.input_id
         JOIN ai_conversation c ON c.id = m.conversation_id
         JOIN ai_channel ch ON ch.id = c.channel_id
         WHERE k.id = $1 AND c.account_id = $2 AND ch.channel = 'staff'",
    )
    .bind(req.call_id)
    .bind(ctx.principal.account_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if call.is_none() {
        return Err(err(404, "12_007_CALL_SCOPE", "调用不存在或无权访问"));
    }
    let tool = sqlx::query(
        "SELECT code, method, mode, input_spec, permission, enabled FROM ai_tool WHERE id = $1 FOR SHARE",
    )
    .bind(req.tool_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(tool) = tool else {
        return Err(err(422, "12_007_TOOL_FORBIDDEN", "工具不存在或未注册"));
    };
    let _code: String = tool.try_get("code").map_err(db)?;
    let method: String = tool.try_get("method").map_err(db)?;
    let mode: String = tool.try_get("mode").map_err(db)?;
    let input_spec: Value = tool.try_get("input_spec").map_err(db)?;
    let permission: String = tool.try_get("permission").map_err(db)?;
    let enabled: bool = tool.try_get("enabled").map_err(db)?;
    if defs::is_hard_forbidden(&method) || defs::is_hard_forbidden(&permission) {
        return Err(err(
            422,
            "12_007_TOOL_FORBIDDEN",
            "工具属于硬禁动作，禁止执行",
        ));
    }
    if !enabled {
        return Err(err(422, "12_007_TOOL_FORBIDDEN", "工具未启用"));
    }
    if !access::has_permission(tx, ctx.principal, &permission, ctx.now).await? {
        return Err(err(
            422,
            "12_007_TOOL_FORBIDDEN",
            "当前账号缺少该工具的办理权限",
        ));
    }
    let input = req
        .input
        .as_object()
        .ok_or_else(|| err(422, "12_007_STATE", "入参必须为对象"))?;
    if let Some(required) = input_spec.get("required").and_then(|v| v.as_array()) {
        for r in required {
            if let Some(f) = r.as_str()
                && !input.contains_key(f)
            {
                return Err(err(422, "12_007_STATE", "缺少必填入参"));
            }
        }
    }
    let spec = target_spec(
        input.get("resource").and_then(|v| v.as_str()).unwrap_or(""),
        &method,
    )
    .ok_or_else(|| err(422, "12_007_STATE", "仅支持受控备注更新类业务动作"))?;
    // 目标对象列表与期望版本
    let mut object_ids: Vec<Uuid> = Vec::new();
    if let Some(arr) = input.get("object_ids").and_then(|v| v.as_array()) {
        for v in arr {
            let id = parse_uuid_value(v).ok_or_else(|| err(422, "12_007_STATE", "对象标识非法"))?;
            if !object_ids.contains(&id) {
                object_ids.push(id);
            }
        }
    }
    if let Some(id) = input.get("object_id").and_then(parse_uuid_value)
        && !object_ids.contains(&id)
    {
        object_ids.push(id);
    }
    if object_ids.is_empty() || object_ids.len() > 100 {
        return Err(err(422, "12_007_STATE", "目标对象数量须在 1-100"));
    }
    if let Some(cnt) = input.get("count").and_then(|v| v.as_i64())
        && cnt != object_ids.len() as i64
    {
        return Err(err(422, "12_007_STATE", "声明数量与实际对象数量不一致"));
    }
    // 变更内容
    let change_val = input
        .get("changes")
        .and_then(|c| c.as_object())
        .and_then(|o| o.get(spec.column))
        .and_then(|v| v.as_str())
        .ok_or_else(|| err(422, "12_007_STATE", "缺少受控字段变更内容"))?;
    if change_val.chars().count() > 2000 {
        return Err(err(422, "12_007_STATE", "变更内容超长"));
    }
    let versions = input.get("versions").and_then(|v| v.as_object());
    let single_exp = input.get("expected_version").and_then(|v| v.as_i64());
    let mut items_preview = Vec::new();
    let mut any_masked = false;
    for oid in &object_ids {
        let masked = check_target_perm(
            pool,
            ctx.principal,
            spec.table,
            spec.column,
            *oid,
            ctx.now,
            "12_007_TOOL_FORBIDDEN",
        )
        .await?;
        any_masked = any_masked || masked;
        let cur_row = sqlx::query(&format!(
            "SELECT row_version, {} AS cur FROM {} WHERE id = $1",
            spec.column, spec.table
        ))
        .bind(oid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some(cur_row) = cur_row else {
            return Err(err(422, "12_007_STATE", "目标原单不存在或不在授权范围"));
        };
        let cur_ver: i64 = cur_row.try_get("row_version").map_err(db)?;
        let before: Option<String> = cur_row.try_get("cur").ok().flatten();
        let masked_val = "***".to_string();
        let before_v: Option<&str> = if masked {
            Some(masked_val.as_str())
        } else {
            before.as_deref()
        };
        let after_v: &str = if masked { &masked_val } else { change_val };
        let expected = versions
            .and_then(|m| m.get(&oid.to_string()).and_then(|v| v.as_i64()))
            .or(single_exp)
            .unwrap_or(cur_ver);
        if expected != cur_ver {
            return Err(err(422, "12_007_STATE", "原单版本已变化，请重新预览"));
        }
        items_preview.push(json!({
            "resource": spec.resource,
            "object_id": oid,
            "expected_version": cur_ver,
            "before": {spec.column: before_v},
            "after": {spec.column: after_v},
        }));
    }
    let changes_for_preview = if any_masked {
        let mut c = input.get("changes").cloned().unwrap_or(json!({}));
        if let Some(o) = c.as_object_mut() {
            o.insert(spec.column.into(), json!("***"));
        }
        c
    } else {
        input.get("changes").cloned().unwrap_or(json!({}))
    };
    let recipients = input.get("recipients").cloned().unwrap_or(json!([]));
    let file_ids = input.get("file_ids").cloned().unwrap_or(json!([]));
    for fv in file_ids.as_array().into_iter().flatten() {
        if let Some(fid) = parse_uuid_value(fv) {
            let ready: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM sys_file WHERE id = $1 AND status = 'ready')",
            )
            .bind(fid)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            if !ready {
                return Err(err(422, "12_007_STATE", "附件不可用"));
            }
        } else {
            return Err(err(422, "12_007_STATE", "附件标识非法"));
        }
    }
    let exp_ts = (ctx.now + Duration::minutes(15)).to_rfc3339();
    let preview = json!({
        "tool_id": req.tool_id,
        "method": method,
        "mode": mode,
        "changes": changes_for_preview,
        "count": object_ids.len(),
        "recipients": recipients,
        "file_ids": file_ids,
        "items": items_preview,
        "expires_at": exp_ts,
    });
    let preview_json = serde_json::to_string(&preview).unwrap_or_default();
    let preview_hash = sha256_hex(&preview_json);
    let request_key = format!("{}:{}:{}", req.call_id, req.tool_id, Uuid::now_v7());
    let op_id: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_operation (call_id, tool_id, request_key, preview, preview_hash, initiated_by, state)
         VALUES ($1,$2,$3,$4,$5,$6,'confirming') RETURNING id",
    )
    .bind(req.call_id)
    .bind(req.tool_id)
    .bind(&request_key)
    .bind(&preview)
    .bind(&preview_hash)
    .bind(ctx.principal.account_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    for (idx, it) in items_preview.iter().enumerate() {
        let oid = it.get("object_id").and_then(parse_uuid_value).unwrap();
        let exp_ver = it
            .get("expected_version")
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        sqlx::query(
            "INSERT INTO ai_operation_item (operation_id, seq, resource, object_id, expected_version, state)
             VALUES ($1,$2,$3,$4,$5,'pending')",
        )
        .bind(op_id)
        .bind((idx + 1) as i32)
        .bind(spec.resource)
        .bind(oid)
        .bind(exp_ver)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.operation.preview",
            object_type: "ai_operation",
            object_id: Some(op_id),
            before: None,
            after: Some(
                json!({"state": "confirming", "count": object_ids.len(), "tool_id": req.tool_id}),
            ),
            reason: None,
        },
    )
    .await?;
    Ok(json!({
        "operation_id": op_id,
        "preview": preview,
        "approval_required": mode == "approve",
    }))
}

async fn apply_items(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    op_id: Uuid,
    preview: &Value,
    table: &str,
    col: &str,
) -> AppResult<Vec<(Uuid, bool)>> {
    let items = preview
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let rows = sqlx::query(
        "SELECT id, object_id, expected_version, state FROM ai_operation_item WHERE operation_id = $1 ORDER BY seq FOR UPDATE",
    )
    .bind(op_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut out = Vec::new();
    for r in rows {
        let item_id: Uuid = r.try_get("id").map_err(db)?;
        let oid: Uuid = r.try_get("object_id").map_err(db)?;
        let state: String = r.try_get("state").map_err(db)?;
        if state != "pending" {
            continue;
        }
        let exp: i64 = r.try_get("expected_version").map_err(db)?;
        let new_val = items
            .iter()
            .find(|it| it.get("object_id").and_then(parse_uuid_value) == Some(oid))
            .and_then(|it| it.get("after"))
            .and_then(|a| a.get(col))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let sql = format!(
            "UPDATE {table} SET {col} = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1 AND row_version = $4 RETURNING row_version"
        );
        let res = sqlx::query_scalar::<_, i64>(&sql)
            .bind(oid)
            .bind(new_val)
            .bind(ctx.now)
            .bind(exp)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
        match res {
            Some(nv) => {
                let result_ref = format!("{}:{}#{}", table, oid, nv);
                sqlx::query(
                    "UPDATE ai_operation_item SET state = 'success', result_ref = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
                )
                .bind(item_id)
                .bind(&result_ref)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
                out.push((item_id, true));
            }
            None => {
                sqlx::query(
                    "UPDATE ai_operation_item SET state = 'failed', reason = '原单版本变化或不可写', row_version = row_version + 1, updated_at = $2 WHERE id = $1",
                )
                .bind(item_id)
                .bind(ctx.now)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
                out.push((item_id, false));
            }
        }
    }
    Ok(out)
}

pub async fn confirm_operation(
    pool: &PgPool,
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    op_id: Uuid,
    expected: i64,
    confirmed: bool,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT call_id, tool_id, request_key, preview, preview_hash, initiated_by, state, row_version FROM ai_operation WHERE id = $1 FOR UPDATE",
    )
    .bind(op_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_008_OPERATION_HIDDEN", "操作单不存在或不可见"));
    };
    let tool_id: Uuid = row.try_get("tool_id").map_err(db)?;
    let preview: Value = row.try_get("preview").map_err(db)?;
    let preview_hash: Option<String> = row.try_get("preview_hash").ok().flatten();
    let initiated_by: Option<Uuid> = row.try_get("initiated_by").ok().flatten();
    let state: String = row.try_get("state").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    if initiated_by != Some(ctx.principal.account_id) {
        return Err(err(409, "12_008_CONFIRM_REQUIRED", "仅原预览发起人可确认"));
    }
    // TBD-105 严格分支 A2：confirmed=false 拒绝且原单零改动、操作单不改状态
    if !confirmed {
        return Err(err(
            409,
            "12_008_CONFIRM_REQUIRED",
            "必须明确确认后才能执行",
        ));
    }
    if state != "confirming" {
        return Err(err(409, "12_008_CONFIRM_REQUIRED", "操作单不在待确认状态"));
    }
    let computed_hash = sha256_hex(&serde_json::to_string(&preview).unwrap_or_default());
    if preview_hash.as_deref().is_some_and(|h| h != computed_hash) {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "预览快照摘要不一致"));
    }
    let expires_at = preview
        .get("expires_at")
        .and_then(|v| v.as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));
    if expires_at.is_some_and(|e| e <= ctx.now) {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "预览已失效，请重新预览"));
    }
    let tool = sqlx::query(
        "SELECT method, mode, permission, enabled FROM ai_tool WHERE id = $1 FOR SHARE",
    )
    .bind(tool_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(tool) = tool else {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "工具已不存在"));
    };
    let method: String = tool.try_get("method").map_err(db)?;
    let mode: String = tool.try_get("mode").map_err(db)?;
    let permission: String = tool.try_get("permission").map_err(db)?;
    let enabled: bool = tool.try_get("enabled").map_err(db)?;
    if !enabled || defs::is_hard_forbidden(&method) || defs::is_hard_forbidden(&permission) {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "工具状态或授权已变化"));
    }
    // 执行前再次核对授权、版本与快照
    if !access::has_permission(tx, ctx.principal, &permission, ctx.now).await? {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "办理权限已失效"));
    }
    let items = preview
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut exec_preview = preview.clone();
    for it in &items {
        let Some(res) = it.get("resource").and_then(|v| v.as_str()) else {
            return Err(err(422, "12_008_PREVIEW_CHANGED", "预览快照缺少业务类型"));
        };
        let Some(oid) = it.get("object_id").and_then(parse_uuid_value) else {
            return Err(err(422, "12_008_PREVIEW_CHANGED", "预览快照对象非法"));
        };
        let exp = it
            .get("expected_version")
            .and_then(|v| v.as_i64())
            .unwrap_or(-1);
        let Some(spec) = target_spec(res, &method) else {
            return Err(err(422, "12_008_PREVIEW_CHANGED", "目标类型不在受控范围"));
        };
        let cur: Option<i64> = sqlx::query_scalar(&format!(
            "SELECT row_version FROM {} WHERE id = $1",
            spec.table
        ))
        .bind(oid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if cur != Some(exp) {
            // 版本变化：标记失效（由 handler 在回滚后落 invalid）
            return Err(err(
                422,
                "12_008_PREVIEW_CHANGED",
                "原单版本已变化，预览失效",
            ));
        }
        let masked = check_target_perm(
            pool,
            ctx.principal,
            spec.table,
            spec.column,
            oid,
            ctx.now,
            "12_008_PREVIEW_CHANGED",
        )
        .await?;
        if masked {
            // 预览生成后字段权限收紧为 masked：不得写入明文，须重新预览生成掩码快照
            let stored_masked = it
                .get("after")
                .and_then(|a| a.get(spec.column))
                .and_then(|v| v.as_str())
                == Some("***");
            if !stored_masked {
                return Err(err(
                    422,
                    "12_008_PREVIEW_CHANGED",
                    "字段权限已收紧为掩码，请重新预览确认",
                ));
            }
            if let Some(arr) = exec_preview.get_mut("items").and_then(|v| v.as_array_mut()) {
                for ei in arr {
                    if ei.get("object_id").and_then(parse_uuid_value) == Some(oid)
                        && let Some(a) = ei.get_mut("after").and_then(|v| v.as_object_mut())
                    {
                        a.insert(spec.column.into(), json!("***"));
                    }
                }
            }
        }
    }
    if mode == "approve" {
        // 送审批：先进入 reviewing（版本 +1），再按模块 10 白名单提交审批；无模板时保留待审批元数据
        sqlx::query(
            "UPDATE ai_operation SET state = 'reviewing', confirmed_by = $2, confirmed_at = $3, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
        )
        .bind(op_id)
        .bind(ctx.principal.account_id)
        .bind(ctx.now)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        let submit_req = hope_workflow::service::SubmitReq {
            resource: "ai_operation".into(),
            object_id: op_id,
            action: "sm1214-1-a01".into(),
            source_version: ver + 1,
            form: json!({
                "preview_hash": computed_hash,
                "items_count": items.len(),
            }),
            file_ids: None,
            prior_id: None,
        };
        let wf_id: Uuid = match hope_workflow::service::submit(tx, ctx, &submit_req).await {
            Ok(v) => v
                .get("instance_id")
                .or_else(|| v.get("id"))
                .and_then(|x| x.as_str())
                .and_then(|x| Uuid::parse_str(x).ok())
                .ok_or_else(|| err(500, "12_008_STATE", "审批实例返回异常"))?,
            Err(e) if e.code == "10_005_NO_TEMPLATE" => {
                // 未配置审批模板：保留 reviewing 与待审批占位实例（不执行任何写入）
                sqlx::query_scalar::<_, Uuid>(
                    "INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, form_snapshot, submitted_at, created_at, updated_at)
                     VALUES ($1,'ai_operation',$2,$3,'sm1214-1-a01',$4,'processing',$5,$6,$6,$6) RETURNING id",
                )
                .bind(format!("AI-OP-{}", op_id.simple()))
                .bind(op_id)
                .bind(ver + 1)
                .bind(ctx.principal.account_id)
                .bind(json!({
                    "call_id": row.try_get::<Uuid,_>("call_id").unwrap_or(Uuid::nil()),
                    "tool_id": tool_id,
                    "request_key": row.try_get::<String,_>("request_key").unwrap_or_default(),
                    "preview_hash": computed_hash,
                    "items_count": items.len(),
                    "preview": preview,
                }))
                .bind(ctx.now)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?
            }
            Err(e) => return Err(e),
        };
        let new_ver: i64 = sqlx::query_scalar(
            "UPDATE ai_operation SET approval_id = $2, row_version = row_version + 0, updated_at = $3 WHERE id = $1 RETURNING row_version",
        )
        .bind(op_id)
        .bind(wf_id)
        .bind(ctx.now)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        audit(
            tx,
            ctx,
            AuditRec {
                action: "ai.operation.review",
                object_type: "ai_operation",
                object_id: Some(op_id),
                before: Some(json!({"state": state})),
                after: Some(json!({"state": "reviewing", "action_code": "sm1214-1-a02"})),
                reason: None,
            },
        )
        .await?;
        return Ok(
            json!({"operation_id": op_id, "state": "reviewing", "approval_id": wf_id, "row_version": new_ver}),
        );
    }
    if mode != "confirm" {
        return Err(err(
            422,
            "12_008_PREVIEW_CHANGED",
            "该工具模式不支持直接确认",
        ));
    }
    // confirm 模式：执行受控写入
    let Some(first_item) = items.first() else {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "预览无目标对象"));
    };
    let res = first_item
        .get("resource")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let Some(spec) = target_spec(res, &method) else {
        return Err(err(422, "12_008_PREVIEW_CHANGED", "目标类型不在受控范围"));
    };
    sqlx::query(
        "UPDATE ai_operation_item SET state = 'unknown', row_version = row_version + 1, updated_at = $2 WHERE operation_id = $1 AND state = 'pending'",
    )
    .bind(op_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    // 执行前先置 running/unknown 防结果不明重放
    sqlx::query(
        "UPDATE ai_operation SET state = 'running', confirmed_by = $2, confirmed_at = $3, row_version = row_version + 1, updated_at = $3 WHERE id = $1",
    )
    .bind(op_id)
    .bind(ctx.principal.account_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "UPDATE ai_operation_item SET state = 'pending', updated_at = $2 WHERE operation_id = $1 AND state = 'unknown'",
    )
    .bind(op_id)
    .bind(ctx.now)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let outs = apply_items(tx, ctx, op_id, &exec_preview, spec.table, spec.column).await?;
    let failed = outs.iter().filter(|(_, ok)| !ok).count();
    let final_state = if failed == 0 {
        "success"
    } else if failed == outs.len() {
        "failed"
    } else {
        "partial"
    };
    let new_ver: i64 = sqlx::query_scalar(
        "UPDATE ai_operation SET state = $2, row_version = row_version + 1, updated_at = $3 WHERE id = $1 RETURNING row_version",
    )
    .bind(op_id)
    .bind(final_state)
    .bind(ctx.now)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let hist = audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.operation.execute",
            object_type: "ai_operation",
            object_id: Some(op_id),
            before: Some(json!({"state": state})),
            after: Some(json!({"state": final_state, "action_code": "sm1214-1-a03"})),
            reason: None,
        },
    )
    .await?;
    let item_rows = sqlx::query(
        "SELECT id, seq, resource, object_id, expected_version, result_ref, state FROM ai_operation_item WHERE operation_id = $1 ORDER BY seq",
    )
    .bind(op_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let items_json: Vec<Value> = item_rows
        .iter()
        .map(|r| {
            json!({
                "id": r.try_get::<Uuid,_>("id").ok(),
                "seq": r.try_get::<i64,_>("seq").ok(),
                "resource": r.try_get::<String,_>("resource").ok(),
                "object_id": r.try_get::<Uuid,_>("object_id").ok(),
                "expected_version": r.try_get::<i64,_>("expected_version").ok(),
                "result_ref": r.try_get::<Option<String>,_>("result_ref").ok().flatten(),
                "state": r.try_get::<String,_>("state").ok(),
            })
        })
        .collect();
    Ok(json!({
        "operation_id": op_id,
        "state": final_state,
        "row_version": new_ver,
        "items": items_json,
        "action_code": "sm1214-1-a03",
        "history_id": hist,
    }))
}

pub async fn retry_preview(
    pool: &PgPool,
    tx: &mut Transaction<'_, Postgres>,
    ctx: &WriteCtx<'_>,
    op_id: Uuid,
    expected: i64,
    item_ids: Option<&[Uuid]>,
) -> AppResult<Value> {
    let row = sqlx::query(
        "SELECT call_id, tool_id, preview, initiated_by, state, row_version FROM ai_operation WHERE id = $1 FOR UPDATE",
    )
    .bind(op_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Err(err(404, "12_009_STATE", "操作单不存在或不可见"));
    };
    let call_id: Uuid = row.try_get("call_id").map_err(db)?;
    let tool_id: Uuid = row.try_get("tool_id").map_err(db)?;
    let preview: Value = row.try_get("preview").map_err(db)?;
    let initiated_by: Option<Uuid> = row.try_get("initiated_by").ok().flatten();
    let state: String = row.try_get("state").map_err(db)?;
    let ver: i64 = row.try_get("row_version").map_err(db)?;
    check_version(expected, ver)?;
    if initiated_by != Some(ctx.principal.account_id) {
        return Err(err(409, "12_009_STATE", "仅原发起人可重试"));
    }
    let selected_raw = item_ids.unwrap_or(&[]);
    if selected_raw.is_empty() || selected_raw.len() > 100 {
        return Err(err(
            422,
            "12_009_ITEM_UNCERTAIN",
            "必须明确指定待重试的失败项",
        ));
    }
    let mut selected_ids: Vec<Uuid> = Vec::new();
    for id in selected_raw {
        if !selected_ids.contains(id) {
            selected_ids.push(*id);
        }
    }
    let item_rows = sqlx::query(
        "SELECT id, seq, resource, object_id, expected_version, state FROM ai_operation_item WHERE operation_id = $1 ORDER BY seq FOR UPDATE",
    )
    .bind(op_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut chosen: Vec<(Uuid, String)> = Vec::new();
    let mut seen = 0usize;
    for r in item_rows {
        let iid: Uuid = r.try_get("id").map_err(db)?;
        if !selected_ids.contains(&iid) {
            continue;
        }
        seen += 1;
        let st: String = r.try_get("state").map_err(db)?;
        if st != "failed" {
            return Err(err(
                422,
                "12_009_ITEM_UNCERTAIN",
                "成功或结果未知的明细不得重试，须人工核实",
            ));
        }
        chosen.push((
            r.try_get("object_id").map_err(db)?,
            r.try_get("resource").map_err(db)?,
        ));
    }
    if seen != selected_ids.len() {
        return Err(err(422, "12_009_ITEM_UNCERTAIN", "包含非本操作单明细项"));
    }
    if !matches!(state.as_str(), "partial" | "failed") {
        return Err(err(422, "12_009_STATE", "仅部分成功或失败状态可重试失败项"));
    }
    if chosen.is_empty() {
        return Err(err(422, "12_009_ITEM_UNCERTAIN", "没有可重试的失败项"));
    }
    let tool = sqlx::query(
        "SELECT method, mode, permission, enabled FROM ai_tool WHERE id = $1 FOR SHARE",
    )
    .bind(tool_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(tool) = tool else {
        return Err(err(422, "12_009_STATE", "工具不存在"));
    };
    let method: String = tool.try_get("method").map_err(db)?;
    let mode: String = tool.try_get("mode").map_err(db)?;
    let permission: String = tool.try_get("permission").map_err(db)?;
    let enabled: bool = tool.try_get("enabled").map_err(db)?;
    if !enabled || defs::is_hard_forbidden(&method) || defs::is_hard_forbidden(&permission) {
        return Err(err(422, "12_009_STATE", "工具已停用或不可用"));
    }
    if !access::has_permission(tx, ctx.principal, &permission, ctx.now).await? {
        return Err(err(422, "12_009_STATE", "工具办理权限已失效"));
    }
    let old_items = preview
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut new_items = Vec::new();
    let mut new_versions: Vec<(Uuid, String, i64)> = Vec::new();
    let mut masked_any = false;
    for (oid, res) in &chosen {
        let Some(spec) = target_spec(res, &method) else {
            return Err(err(422, "12_009_STATE", "目标类型不受支持"));
        };
        let Some(old_it) = old_items
            .iter()
            .find(|it| it.get("object_id").and_then(parse_uuid_value) == Some(*oid))
        else {
            return Err(err(
                422,
                "12_009_PREVIEW_CHANGED",
                "原预览缺少对应明细，请重新预览",
            ));
        };
        let change_val = old_it
            .get("after")
            .and_then(|a| a.get(spec.column))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let cur_row = sqlx::query(&format!(
            "SELECT row_version, {} AS cur FROM {} WHERE id = $1",
            spec.column, spec.table
        ))
        .bind(oid)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let Some(cur_row) = cur_row else {
            return Err(err(
                422,
                "12_009_PREVIEW_CHANGED",
                "原单已不存在，请重新预览",
            ));
        };
        // 失败项重试按原单当前版本与当前值重建预览（新单 expected_version 使用当前版本）
        let cur_ver: i64 = cur_row.try_get("row_version").map_err(db)?;
        let cur_val: Option<String> = cur_row.try_get("cur").ok().flatten();
        let masked = check_target_perm(
            pool,
            ctx.principal,
            spec.table,
            spec.column,
            *oid,
            ctx.now,
            "12_009_PREVIEW_CHANGED",
        )
        .await?;
        masked_any = masked_any || masked;
        if !masked && change_val == "***" {
            return Err(err(
                422,
                "12_009_PREVIEW_CHANGED",
                "原预览为掩码值，请重新发起预览",
            ));
        }
        let masked_val = "***".to_string();
        let before_v: Option<&str> = if masked {
            Some(masked_val.as_str())
        } else {
            cur_val.as_deref()
        };
        let after_v: &str = if masked {
            masked_val.as_str()
        } else {
            change_val.as_str()
        };
        new_items.push(json!({
            "resource": spec.resource,
            "object_id": oid,
            "expected_version": cur_ver,
            "before": {spec.column: before_v},
            "after": {spec.column: after_v},
        }));
        new_versions.push((*oid, spec.resource.to_string(), cur_ver));
    }
    let new_preview = {
        let mut p = preview.clone();
        if let Some(o) = p.as_object_mut() {
            o.insert("items".into(), json!(new_items));
            o.insert("count".into(), json!(chosen.len()));
            if masked_any && let Some(ch) = o.get_mut("changes").and_then(|v| v.as_object_mut()) {
                for k in ["note", "remark"] {
                    if ch.contains_key(k) {
                        ch.insert(k.into(), json!("***"));
                    }
                }
            }
            o.insert(
                "expires_at".into(),
                json!((ctx.now + Duration::minutes(15)).to_rfc3339()),
            );
            o.insert("prior_operation_id".into(), json!(op_id.to_string()));
            o.insert(
                "prior_item_ids".into(),
                json!(
                    selected_ids
                        .iter()
                        .map(|id| id.to_string())
                        .collect::<Vec<_>>()
                ),
            );
        }
        p
    };
    let new_hash = sha256_hex(&serde_json::to_string(&new_preview).unwrap_or_default());
    let request_key = format!("{}:{}:{}", call_id, tool_id, Uuid::now_v7());
    let new_op: Uuid = sqlx::query_scalar(
        "INSERT INTO ai_operation (call_id, tool_id, request_key, preview, preview_hash, initiated_by, state)
         VALUES ($1,$2,$3,$4,$5,$6,'confirming') RETURNING id",
    )
    .bind(call_id)
    .bind(tool_id)
    .bind(&request_key)
    .bind(&new_preview)
    .bind(&new_hash)
    .bind(ctx.principal.account_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    for (idx, (oid, res, exp)) in new_versions.iter().enumerate() {
        sqlx::query(
            "INSERT INTO ai_operation_item (operation_id, seq, resource, object_id, expected_version, state)
             VALUES ($1,$2,$3,$4,$5,'pending')",
        )
        .bind(new_op)
        .bind((idx + 1) as i32)
        .bind(res)
        .bind(oid)
        .bind(exp)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    audit(
        tx,
        ctx,
        AuditRec {
            action: "ai.operation.retry_preview",
            object_type: "ai_operation",
            object_id: Some(new_op),
            before: None,
            after: Some(json!({
                "state": "confirming",
                "prior_operation_id": op_id,
                "items": chosen.len()
            })),
            reason: None,
        },
    )
    .await?;
    let _ = parse_decimal;
    Ok(json!({
        "operation_id": new_op,
        "state": "confirming",
        "preview": new_preview,
        "approval_required": mode == "approve",
        "row_version": 1
    }))
}
