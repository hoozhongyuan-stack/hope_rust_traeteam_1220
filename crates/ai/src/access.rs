use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult, Principal, Realm, TargetObject};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::models::ConversationActor;

pub fn err(status: u16, code: &str, msg: &str) -> ApiError {
    ApiError::new(status, code, msg)
}

pub fn db(e: sqlx::Error) -> ApiError {
    ApiError::internal(e)
}

pub fn ai_target(principal: &Principal) -> TargetObject {
    TargetObject {
        resource: "ai",
        id: Uuid::nil(),
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        customer_id: principal.customer_id,
        ..Default::default()
    }
}

pub async fn authorize_ai(
    pool: &PgPool,
    req_id: &str,
    principal: &Principal,
    permission: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if principal.realm != Realm::Staff {
        return Err(ApiError::forbidden("需要员工身份"));
    }
    let target = ai_target(principal);
    hope_iam::authorize_or_deny(pool, req_id, principal, &target, "ai", permission, now).await?;
    Ok(())
}

pub async fn has_permission(
    pool: &mut PgConnection,
    principal: &Principal,
    permission: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let rules =
        hope_iam::load_rules_in(pool, principal.account_id, principal.member_id, now).await?;
    Ok(rules.iter().any(|r| {
        r.effect == hope_core::Effect::Allow
            && (r.resource == "ai" || r.resource == "*")
            && (r.action == permission || r.action == "*")
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    }))
}

/// 当前员工是否仍具有效任职且账号启用（撤权/离职后旧会话即时失效）。
pub async fn staff_active(
    pool: &mut PgConnection,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if principal.realm != Realm::Staff {
        return Ok(false);
    }
    let Some(emp) = principal.employee_id else {
        return Ok(false);
    };
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT a.state, e.state FROM iam_account a JOIN org_employee e ON e.id = $2 WHERE a.id = $1",
    )
    .bind(principal.account_id)
    .bind(emp)
    .fetch_optional(&mut *pool)
    .await
    .map_err(db)?;
    let Some((acc_state, emp_state)) = row else {
        return Ok(false);
    };
    if acc_state != "active" || !matches!(emp_state.as_str(), "active" | "leave") {
        return Ok(false);
    }
    // 至少存在一条当前有效角色绑定（或岗位角色）
    let has_binding: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM iam_binding b WHERE b.account_id = $1 AND b.revoked_at IS NULL
              AND b.starts_at <= $3 AND (b.ends_at IS NULL OR b.ends_at > $3)
            UNION ALL
            SELECT 1 FROM org_assignment a JOIN org_position_role pr ON pr.position_id = a.position_id
             WHERE a.employee_id = $2 AND a.starts_at <= $3 AND (a.ends_at IS NULL OR a.ends_at > $3)
        )",
    )
    .bind(principal.account_id)
    .bind(emp)
    .bind(now)
    .fetch_one(&mut *pool)
    .await
    .map_err(db)?;
    Ok(has_binding)
}

/// 客户成员仍有效（企业、成员状态、站点授权）。
pub async fn customer_member_active(
    pool: &mut PgConnection,
    principal: &Principal,
    now: DateTime<Utc>,
) -> AppResult<Option<Uuid>> {
    if principal.realm != Realm::Customer {
        return Ok(None);
    }
    let Some(customer_id) = principal.customer_id else {
        return Ok(None);
    };
    let member: Option<(Uuid, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT id, state, ends_at FROM iam_member WHERE account_id = $1 AND customer_id = $2",
    )
    .bind(principal.account_id)
    .bind(customer_id)
    .fetch_optional(&mut *pool)
    .await
    .map_err(db)?;
    let Some((member_id, state, ends_at)) = member else {
        return Ok(None);
    };
    if state != "active" || ends_at.is_some_and(|e| e <= now) {
        return Ok(None);
    }
    if let Some(site_id) = principal.site_id {
        let site_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM iam_member_site WHERE member_id = $1 AND site_id = $2 AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3))",
        )
        .bind(member_id)
        .bind(site_id)
        .bind(now)
        .fetch_one(&mut *pool)
        .await
        .map_err(db)?;
        if !site_ok {
            return Ok(None);
        }
    }
    let cust: Option<(String, Option<DateTime<Utc>>, String)> =
        sqlx::query_as("SELECT lifecycle, deleted_at, cooperation FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_optional(&mut *pool)
            .await
            .map_err(db)?;
    let Some((lifecycle, deleted_at, cooperation)) = cust else {
        return Ok(None);
    };
    if deleted_at.is_some() || lifecycle == "disabled" || cooperation == "ended" {
        return Ok(None);
    }
    Ok(Some(member_id))
}

pub fn actor_from_principal(principal: &Principal) -> ConversationActor {
    ConversationActor {
        realm: match principal.realm {
            Realm::Staff => "staff",
            Realm::Customer => "portal",
        },
        account_id: Some(principal.account_id),
        visitor_key: None,
        customer_id: principal.customer_id,
        member_id: principal.member_id,
        employee_id: principal.employee_id,
        site_id: principal.site_id,
    }
}

pub fn public_actor(site_id: Uuid, visitor_key: Option<String>) -> ConversationActor {
    ConversationActor {
        realm: "public",
        account_id: None,
        visitor_key,
        customer_id: None,
        member_id: None,
        employee_id: None,
        site_id: Some(site_id),
    }
}

/// 会话归属绑定校验（公开站点 / 客户企业成员 / 员工本人）。
type OwnConvRow = (
    Uuid,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
    String,
    Option<Uuid>,
);

pub async fn own_conversation(
    pool: &PgPool,
    actor: &ConversationActor,
    conversation_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<Option<ConversationInfo>> {
    let mut conn = pool.acquire().await.map_err(db)?;
    let row: Option<OwnConvRow> =
        sqlx::query_as(
            "SELECT channel_id, account_id, visitor_key, member_id, state, (SELECT site_id FROM ai_channel WHERE id = ai_conversation.channel_id) FROM ai_conversation WHERE id = $1",
        )
        .bind(conversation_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db)?;
    let Some((channel_id, account_id, visitor_key, member_id, state, site_id)) = row else {
        return Ok(None);
    };
    let ok = match actor.realm {
        "public" => {
            actor.site_id.is_some()
                && site_id == actor.site_id
                && visitor_key.as_deref() == actor.visitor_key.as_deref()
        }
        "portal" => {
            actor.account_id.is_some()
                && account_id == actor.account_id
                && actor.customer_id.is_some()
                && actor.member_id.is_some()
                && (member_id.is_none() || member_id == actor.member_id)
                && actor.site_id.is_none_or(|s| site_id == Some(s))
                && customer_member_active(&mut conn, &principal_stub(actor), now)
                    .await?
                    .is_some()
        }
        _ => {
            actor.account_id.is_some()
                && account_id == actor.account_id
                && actor
                    .site_id
                    .is_none_or(|s| site_id == Some(s) || site_id.is_none())
                && principal_stub(actor).realm == Realm::Staff
        }
    };
    if !ok {
        return Ok(None);
    }
    Ok(Some(ConversationInfo {
        id: conversation_id,
        channel_id,
        account_id,
        visitor_key,
        member_id,
        state,
        site_id,
        row_version: 0,
        last_seq: 0,
    }))
}

#[derive(Debug, Clone)]
pub struct ConversationInfo {
    pub id: Uuid,
    pub channel_id: Uuid,
    pub account_id: Option<Uuid>,
    pub visitor_key: Option<String>,
    pub member_id: Option<Uuid>,
    pub state: String,
    pub site_id: Option<Uuid>,
    pub row_version: i64,
    pub last_seq: i64,
}

fn principal_stub(actor: &ConversationActor) -> Principal {
    Principal {
        account_id: actor.account_id.unwrap_or(Uuid::nil()),
        realm: if actor.realm == "portal" {
            Realm::Customer
        } else {
            Realm::Staff
        },
        employee_id: actor.employee_id,
        customer_id: actor.customer_id,
        member_id: actor.member_id,
        session_id: Uuid::nil(),
        site_id: actor.site_id,
        entity_id: None,
        display_name: String::new(),
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    }
}

/// 历史会话/引用在当前权限下的有效访问：员工需有效任职 + AI 入口权限，
/// 携带业务上下文的会话还须原单读取仍存在且未被撤权。
pub async fn conversation_still_authorized(
    pool: &mut PgConnection,
    principal: &Principal,
    conversation_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let ctx: Option<(Option<Value>,)> =
        sqlx::query_as("SELECT subject FROM ai_conversation WHERE id = $1")
            .bind(conversation_id)
            .fetch_optional(&mut *pool)
            .await
            .map_err(db)?;
    let Some((subject,)) = ctx else {
        return Ok(false);
    };
    if principal.realm == Realm::Staff {
        if !staff_active(pool, principal, now).await? {
            return Ok(false);
        }
        // 至少仍具备 AI 员工入口权限
        if !has_permission(pool, principal, "api.12.023", now).await?
            && !has_permission(pool, principal, "api.12.024", now).await?
            && !has_permission(pool, principal, "api.12.087", now).await?
            && !has_permission(pool, principal, "api.12.032", now).await?
        {
            return Ok(false);
        }
        if let Some(subj) = subject.as_ref()
            && let Some(res) = subj.get("resource").and_then(|v| v.as_str())
        {
            // G14：原单仍存在且版本未变；字段级权限吊销通过字段码白名单与入口权限间接复核
            let obj_id = subj
                .get("object_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            let sv = subj.get("source_version").and_then(|v| v.as_i64());
            if let (Some(oid), Some(version)) = (obj_id, sv)
                && !source_object_accessible(pool, principal, res, oid, version, now).await?
            {
                return Ok(false);
            }
        }
    } else if principal.realm == Realm::Customer
        && customer_member_active(pool, principal, now)
            .await?
            .is_none()
    {
        return Ok(false);
    }
    Ok(true)
}

use serde_json::Value;

async fn source_object_accessible(
    pool: &mut PgConnection,
    _principal: &Principal,
    resource: &str,
    object_id: Uuid,
    version: i64,
    _now: DateTime<Utc>,
) -> AppResult<bool> {
    let table = match resource {
        "crm_customer" => "crm_customer",
        "crm_lead" => "crm_lead",
        "crm_opportunity" => "crm_opportunity",
        "ct_contract" => "ct_contract",
        "pm_project" => "pm_project",
        "svc_ticket" => "svc_ticket",
        _ => return Ok(false),
    };
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = $1 AND row_version >= $2)");
    let ok: bool = sqlx::query_scalar(&sql)
        .bind(object_id)
        .bind(version)
        .fetch_one(&mut *pool)
        .await
        .map_err(db)?;
    // 账号若已无任何有效角色（撤权），上层 staff_active 已拦截
    Ok(ok)
}

/// 正文可见性：本人有效接管客服、可办评价关联会话的质检员、或授权智能体管理员。
pub async fn can_read_message_body(
    pool: &mut PgConnection,
    principal: &Principal,
    conversation_id: Uuid,
    message_id: Uuid,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    if principal.realm != Realm::Staff {
        return Ok(false);
    }
    if !staff_active(pool, principal, now).await? {
        return Ok(false);
    }
    let Some(emp) = principal.employee_id else {
        return Ok(false);
    };
    let active_handoff: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_handoff WHERE conversation_id = $1 AND employee_id = $2 AND accepted_at IS NOT NULL AND ended_at IS NULL)",
    )
    .bind(conversation_id)
    .bind(emp)
    .fetch_one(&mut *pool)
    .await
    .map_err(db)?;
    if active_handoff {
        return Ok(true);
    }
    let qa_owner: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM ai_feedback f JOIN ai_message m ON m.id = f.message_id WHERE f.message_id = $1 AND m.conversation_id = $2 AND f.owner_id = $3)",
    )
    .bind(message_id)
    .bind(conversation_id)
    .bind(emp)
    .fetch_one(&mut *pool)
    .await
    .map_err(db)?;
    if qa_owner {
        return Ok(true);
    }
    // 授权智能体管理员（持有完整记录管理权限 api.12.050 / 062）
    Ok(has_permission(pool, principal, "api.12.050", now).await?
        || has_permission(pool, principal, "api.12.062", now).await?)
}
