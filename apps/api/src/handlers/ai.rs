use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hope_ai::access;
use hope_ai::chat;
use hope_ai::defs;
use hope_ai::models::*;
use hope_ai::query;
use hope_ai::service;
use hope_core::response::Page;
use hope_core::{ApiError, Principal, Realm};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx, extract_cookie, header_str};
use crate::handlers::{WriteStart, finish_write_snapshot, if_match, start_write};
use crate::state::AppState;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

fn require_if_match(req_id: &str, headers: &HeaderMap) -> Result<i64, ApiErr> {
    let raw = if_match(headers).ok_or_else(|| ApiErr::new(req_id, ApiError::version_required()))?;
    let trimmed = raw.trim().trim_matches('"').trim();
    let value: i64 = trimmed.parse().map_err(|_| {
        ApiErr::new(
            req_id,
            ApiError::invalid_field("If-Match", "If-Match 须为正整数版本号"),
        )
    })?;
    if value < 1 {
        return Err(ApiErr::new(
            req_id,
            ApiError::invalid_field("If-Match", "If-Match 须为正整数版本号"),
        ));
    }
    Ok(value)
}

fn parse_params(raw: Option<String>) -> HashMap<String, String> {
    serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default()
}

fn parse_after_param(
    req_id: &str,
    params: &HashMap<String, String>,
    code: &str,
    stream: bool,
) -> Result<i64, ApiErr> {
    let Some(raw) = params.get("after") else {
        return Ok(0);
    };
    let suffix = if stream { "STREAM" } else { "CURSOR" };
    let n: i64 = raw.parse().map_err(|_| {
        ApiErr::new(
            req_id,
            ApiError::new(400, format!("12_{code}_{suffix}"), "after 必须为整数"),
        )
    })?;
    if n < 0 {
        return Err(ApiErr::new(
            req_id,
            ApiError::new(400, format!("12_{code}_{suffix}"), "after 不得为负数"),
        ));
    }
    Ok(n)
}

fn with_no_store(mut resp: Response) -> Response {
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

fn parse_query_uuid(
    params: &HashMap<String, String>,
    key: &str,
    code: &str,
) -> Result<Option<Uuid>, ApiErr> {
    match params.get(key) {
        None => Ok(None),
        Some(v) => Uuid::parse_str(v)
            .map(Some)
            .map_err(|_| ApiErr::new("", ApiError::new(422, code, "筛选值非法"))),
    }
}

fn public_principal(site_id: Uuid) -> Principal {
    Principal {
        account_id: site_id,
        realm: Realm::Staff,
        employee_id: None,
        customer_id: None,
        member_id: None,
        session_id: Uuid::nil(),
        site_id: Some(site_id),
        entity_id: None,
        display_name: String::new(),
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    }
}

async fn verify_public(
    state: &AppState,
    req_id: &str,
    headers: &HeaderMap,
    require_origin: bool,
) -> Result<Uuid, ApiErr> {
    hope_crm::public::verify_public_request(
        &state.pool,
        header_str(headers, "host"),
        header_str(headers, "origin"),
        header_str(headers, "referer"),
        require_origin,
        true,
    )
    .await
    .map_err(|e| api_err(req_id, e))
}

async fn visitor_key_for(state: &AppState, headers: &HeaderMap, site_id: Uuid) -> Option<String> {
    if let Some(v) = header_str(headers, "x-visitor-key") {
        let v = v.trim().to_string();
        if !v.is_empty() && v.len() <= 96 {
            return Some(v);
        }
    }
    let token = extract_cookie(headers, hope_crm::public::VISITOR_COOKIE);
    match hope_crm::public::authenticate_visitor(
        &state.pool,
        token.as_deref(),
        site_id,
        state.now(),
    )
    .await
    {
        Ok((_, visitor_key, _)) => Some(visitor_key),
        Err(_) => None,
    }
}

async fn require_portal(
    state: &AppState,
    req_id: &str,
    principal: &Principal,
) -> Result<(), ApiErr> {
    if principal.realm != Realm::Customer {
        return Err(api_err(req_id, ApiError::forbidden("客户会话专属接口")));
    }
    let Some(customer_id) = principal.customer_id else {
        return Err(api_err(
            req_id,
            ApiError::forbidden("当前账号未绑定客户企业"),
        ));
    };
    let now = state.now();
    let member: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM iam_member WHERE account_id = $1 AND customer_id = $2 AND state = 'active' AND (ends_at IS NULL OR ends_at > $3)",
    )
    .bind(principal.account_id)
    .bind(customer_id)
    .bind(now)
    .fetch_optional(&state.pool)
    .await
    .map_err(|e| api_err(req_id, ApiError::internal(e)))?;
    let Some((member_id,)) = member else {
        return Err(api_err(req_id, ApiError::forbidden("客户成员无效或已过期")));
    };
    if let Some(site_id) = principal.site_id {
        let site_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM iam_member_site WHERE member_id = $1 AND site_id = $2 AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3))",
        )
        .bind(member_id)
        .bind(site_id)
        .bind(now)
        .fetch_one(&state.pool)
        .await
        .map_err(|e| api_err(req_id, ApiError::internal(e)))?;
        if !site_ok {
            return Err(api_err(
                req_id,
                ApiError::forbidden("当前站点未授权该客户成员"),
            ));
        }
        let site: Option<(String, Option<chrono::DateTime<chrono::Utc>>, Value)> =
            sqlx::query_as("SELECT status, deleted_at, portal_policy FROM cms_site WHERE id = $1")
                .bind(site_id)
                .fetch_optional(&state.pool)
                .await
                .map_err(|e| api_err(req_id, ApiError::internal(e)))?;
        let Some((status, deleted_at, policy)) = site else {
            return Err(api_err(req_id, ApiError::forbidden("站点不可用")));
        };
        let disabled = deleted_at.is_some() || matches!(status.as_str(), "disabled" | "recycled");
        let portal_off = policy
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|v| !v);
        if disabled || portal_off {
            return Err(api_err(
                req_id,
                ApiError::forbidden("当前站点未开放客户门户"),
            ));
        }
    }
    let customer: Option<(String, Option<chrono::DateTime<chrono::Utc>>, String)> =
        sqlx::query_as("SELECT lifecycle, deleted_at, cooperation FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(req_id, ApiError::internal(e)))?;
    let Some((lifecycle, deleted_at, cooperation)) = customer else {
        return Err(api_err(req_id, ApiError::forbidden("客户企业不可用")));
    };
    if deleted_at.is_some() || lifecycle == "disabled" || cooperation == "ended" {
        return Err(api_err(req_id, ApiError::forbidden("客户企业已停用")));
    }
    Ok(())
}

fn respond_list(req_id: &str, data: Value) -> ApiOk {
    let items = data.get("items").cloned().unwrap_or(json!([]));
    let page_v = data.get("page").cloned().unwrap_or(json!({}));
    let page = Page {
        has_more: page_v
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        next_cursor: page_v
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(String::from),
        total: None,
    };
    ApiOk(hope_core::response::ok_page(
        req_id,
        json!({"items": items}),
        page,
    ))
}

fn sse_response(req_id: &str, payload: String) -> Response {
    let mut resp = (StatusCode::OK, payload).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp.headers_mut().insert(
        header::HeaderName::from_static("x-request-id"),
        HeaderValue::from_str(req_id).unwrap_or(HeaderValue::from_static("")),
    );
    resp
}

fn with_visitor_cookie(mut resp: Response, visitor_key: &str) -> Response {
    if let Ok(v) = HeaderValue::from_str(&format!(
        "{}={}; Path=/; HttpOnly; SameSite=Lax",
        hope_crm::public::VISITOR_COOKIE,
        visitor_key
    )) {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    resp
}

// ---------------------------------------------------------------------------
// 员工配置写接口 001～006、033、034
// ---------------------------------------------------------------------------
pub async fn create_model(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ModelCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.001", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_model.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_model",
        None,
        service::create_model(&mut tx, &wctx, &body).await
    );
    let id = data
        .get("model_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_model", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_agent(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<AgentCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.002", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_agent.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_agent",
        None,
        service::create_agent(&mut tx, &wctx, &body).await
    );
    let id = data
        .get("agent_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_agent", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(agent_id): Path<Uuid>,
    ApiJson(body): ApiJson<VersionCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.003", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_version.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_version",
        None,
        service::create_version(&mut tx, &wctx, agent_id, expected, &body).await
    );
    let id = data
        .get("version_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_version", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_egress(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(version_id): Path<Uuid>,
    ApiJson(body): ApiJson<EgressCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.004", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_egress.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_egress",
        None,
        service::create_egress(&mut tx, &wctx, version_id, &body).await
    );
    let id = data
        .get("grant_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_egress", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_channel(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(version_id): Path<Uuid>,
    ApiJson(body): ApiJson<ChannelCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.005", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_channel.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_channel",
        None,
        service::create_channel(&mut tx, &wctx, version_id, &body).await
    );
    let id = data
        .get("channel_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_channel", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_quota(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<QuotaCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.006", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_quota.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_quota",
        None,
        service::create_quota(&mut tx, &wctx, &body).await
    );
    let id = data
        .get("quota_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_quota", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_tool(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ToolCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.033", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_tool.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_tool",
        None,
        service::create_tool(&mut tx, &wctx, &body).await
    );
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_tool", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn patch_agent(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(agent_id): Path<Uuid>,
    ApiJson(body): ApiJson<AgentPatch>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.034", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_agent.patch";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_agent",
        Some(agent_id),
        service::patch_agent(&mut tx, &wctx, agent_id, expected, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_agent", agent_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 状态机动作（035～049、089、090）
// ---------------------------------------------------------------------------
struct ActionCall {
    resource: &'static str,
    id: Uuid,
    act: String,
    body: ActionReq,
}

macro_rules! action_wrapper {
    ($name:ident, $res:literal) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path((id, act)): Path<(Uuid, String)>,
            ApiJson(body): ApiJson<ActionReq>,
        ) -> ApiResult {
            handle_action(
                state,
                ctx,
                headers,
                principal,
                ActionCall {
                    resource: $res,
                    id,
                    act,
                    body,
                },
            )
            .await
        }
    };
}

action_wrapper!(action_agent, "ai-agent");
action_wrapper!(action_model, "ai-model");
action_wrapper!(action_version, "ai-version");
action_wrapper!(action_channel, "ai-channel");
action_wrapper!(action_egress, "ai-egress");
action_wrapper!(action_tool, "ai-tool");
action_wrapper!(action_conversation, "ai-conversation");
action_wrapper!(action_feedback, "ai-feedback");

async fn handle_action(
    state: AppState,
    ctx: RequestCtx,
    headers: HeaderMap,
    principal: Principal,
    call: ActionCall,
) -> ApiResult {
    let ActionCall {
        resource,
        id,
        act,
        body,
    } = call;
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    let act = act.to_ascii_lowercase();
    let Some(perm) = defs::action_permission(resource, &act) else {
        return Err(api_err(&req_id, ApiError::not_found()));
    };
    if resource == "ai-egress" && !matches!(act.as_str(), "sm1206-1-a03" | "sm1206-1-a04") {
        return Err(api_err(&req_id, ApiError::not_found()));
    }
    access::authorize_ai(&state.pool, &req_id, &principal, perm, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = format!("{resource}.{act}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match resource {
        "ai-agent" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            service::action_agent(&mut tx, &wctx, id, expected, &act, &body.reason).await
        ),
        "ai-model" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            service::action_model(&mut tx, &wctx, id, expected, &act, &body.reason).await
        ),
        "ai-version" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            service::action_version(&mut tx, &wctx, id, expected, &act, &body).await
        ),
        "ai-channel" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            service::action_channel(&mut tx, &wctx, id, expected, &act, &body.reason).await
        ),
        "ai-egress" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            service::revoke_egress(&mut tx, &wctx, id, expected, &act, &body.reason).await
        ),
        "ai-tool" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            service::action_tool(&mut tx, &wctx, id, expected, &act, &body.reason).await
        ),
        "ai-conversation" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            chat::action_conversation(&mut tx, &wctx, id, expected, &act, &body.reason).await
        ),
        "ai-feedback" => crate::svc_try!(
            state,
            tx,
            &req_id,
            principal,
            &action,
            resource,
            Some(id),
            chat::process_feedback(&mut tx, &wctx, id, expected, &body.reason).await
        ),
        _ => return Err(api_err(&req_id, ApiError::not_found())),
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        (resource, id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 008 确认 / 009 重试
// ---------------------------------------------------------------------------
pub async fn confirm_operation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(op_id): Path<Uuid>,
    ApiJson(body): ApiJson<ConfirmReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.008", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_operation.confirm";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match chat::confirm_operation(
        &state.pool,
        &mut tx,
        &wctx,
        op_id,
        expected,
        body.confirmed,
    )
    .await
    {
        Ok(d) => d,
        Err(e) => {
            let _ = tx.rollback().await;
            if e.code == "12_008_PREVIEW_CHANGED" {
                let _ = sqlx::query(
                    "UPDATE ai_operation SET state = 'invalid', row_version = row_version + 1, updated_at = $2 WHERE id = $1 AND state = 'confirming'",
                )
                .bind(op_id)
                .bind(state.now())
                .execute(&state.pool)
                .await;
                let _ = sqlx::query(
                    "UPDATE ai_operation_item SET state = 'failed', reason = '预览失效未执行', row_version = row_version + 1, updated_at = $2 WHERE operation_id = $1 AND state IN ('pending','unknown')",
                )
                .bind(op_id)
                .bind(state.now())
                .execute(&state.pool)
                .await;
            }
            return Err(api_err(&req_id, e));
        }
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_operation", op_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn retry_preview(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(op_id): Path<Uuid>,
    ApiJson(body): ApiJson<RetryPreviewReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.009", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_operation.retry_preview";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_operation",
        Some(op_id),
        chat::retry_preview(
            &state.pool,
            &mut tx,
            &wctx,
            op_id,
            expected,
            body.item_ids.as_deref()
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_operation", op_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 007 预览 / 010 接单 / 086 坐席发言 / 087 上下文会话
// ---------------------------------------------------------------------------
pub async fn preview_operation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<PreviewReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.007", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_operation.preview";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_operation",
        None,
        chat::preview_operation(&state.pool, &mut tx, &wctx, &body).await
    );
    let id = data
        .get("operation_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_operation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn accept_handoff(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(handoff_id): Path<Uuid>,
    body: Bytes,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.010", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let payload: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| api_err(&req_id, ApiError::bad_request("请求体非法")))?
    };
    let action = "ai_handoff.accept";
    let mut tx = match start_write(&state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_handoff",
        Some(handoff_id),
        chat::accept_handoff(&mut tx, &wctx, handoff_id, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_handoff", handoff_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn context_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ContextConversationReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.087", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_context_conversation.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_conversation",
        None,
        chat::create_context_conversation(&state.pool, &mut tx, &wctx, &body).await
    );
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_conversation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 对话：员工 023～026 / 032 / 029 / 086
// ---------------------------------------------------------------------------
pub async fn create_staff_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ConversationCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.023", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_conversation.staff.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let actor = access::actor_from_principal(&principal);
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_conversation",
        None,
        chat::create_conversation(
            &mut tx,
            &wctx,
            &actor,
            body.channel_id,
            body.subject.clone(),
            "023"
        )
        .await
    );
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_conversation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

struct SendHttp<'a> {
    req_id: &'a str,
    headers: &'a HeaderMap,
    principal: &'a Principal,
    actor: &'a ConversationActor,
    conversation_id: Uuid,
    code: &'a str,
    action: &'a str,
    origin: &'a str,
}

async fn send_message_common(state: &AppState, msg: SendHttp<'_>, body: MessageSend) -> ApiResult {
    let SendHttp {
        req_id,
        headers,
        principal,
        actor,
        conversation_id,
        code,
        action,
        origin,
    } = msg;
    let expected = require_if_match(req_id, headers)?;
    let mut tx = match start_write(state, principal, action, headers, &body)
        .await
        .map_err(|e| api_err(req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let mut wctx = hope_iam::WriteCtx::new(req_id, principal, now, origin);
    wctx.site_id = actor.site_id;
    let file_ids = body.file_ids.clone().unwrap_or_default();
    let data = match chat::send_message(
        &state.pool,
        &mut tx,
        &wctx,
        chat::SendInput {
            conversation_id,
            actor,
            expected,
            body: &body.body,
            file_ids: &file_ids,
            code,
        },
    )
    .await
    {
        Ok(d) => d,
        Err(e) => {
            let _ = tx.rollback().await;
            if e.code.ends_with("_SOURCE_CHANGED") {
                let _ = sqlx::query(
                    "UPDATE ai_conversation SET subject = jsonb_set(COALESCE(subject,'{}'::jsonb), '{stale}', 'true'::jsonb), row_version = row_version + 1, updated_at = $2 WHERE id = $1",
                )
                .bind(conversation_id)
                .bind(now)
                .execute(&state.pool)
                .await;
            }
            return Err(api_err(req_id, e));
        }
    };
    finish_write_snapshot(
        state,
        tx,
        principal,
        action,
        headers,
        ("ai_conversation", conversation_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(req_id, e))?;
    Ok(ApiOk::new(req_id, data))
}

pub async fn send_staff_message(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<MessageSend>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.024", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let actor = access::actor_from_principal(&principal);
    send_message_common(
        &state,
        SendHttp {
            req_id: &req_id,
            headers: &headers,
            principal: &principal,
            actor: &actor,
            conversation_id,
            code: "024",
            action: "ai_conversation.staff.message",
            origin: "api",
        },
        body,
    )
    .await
}

pub async fn read_staff_messages(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.025", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let params = parse_params(raw);
    let after = parse_after_param(&req_id, &params, "025", false)?;
    let limit = params
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(20);
    let actor = access::actor_from_principal(&principal);
    let data = query::read_messages(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        query::ReadReq {
            after,
            cursor: params.get("cursor").map(String::as_str),
            limit,
            code: "025",
        },
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(respond_list(&req_id, data))
}

pub async fn feedback_staff(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<FeedbackCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.026", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_feedback.staff.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let actor = access::actor_from_principal(&principal);
    let conv: Option<Uuid> =
        sqlx::query_scalar("SELECT conversation_id FROM ai_message WHERE id = $1")
            .bind(body.message_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let Some(conv) = conv else {
        return Err(api_err(
            &req_id,
            ApiError::new(422, "12_026_ANSWER_INVALID", "回答不存在"),
        ));
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_feedback",
        None,
        chat::create_feedback(&mut tx, &wctx, &actor, conv, &body, "026").await
    );
    let id = data
        .get("feedback_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_feedback", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn detail_staff_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.032", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let actor = access::actor_from_principal(&principal);
    let data = query::conversation_detail(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        "032",
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(with_no_store(ApiOk::new(&req_id, data).into_response()))
}

pub async fn stream_staff_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.029", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let params = parse_params(raw);
    let after = parse_after_param(&req_id, &params, "029", true)?;
    let actor = access::actor_from_principal(&principal);
    let payload = query::stream_payload(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        after,
        "029",
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(sse_response(&req_id, payload))
}

pub async fn staff_reply(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<StaffReplyReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&req_id, &headers)?;
    access::authorize_ai(&state.pool, &req_id, &principal, "api.12.086", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let action = "ai_message.staff_reply";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_message",
        None,
        chat::staff_reply(&mut tx, &wctx, conversation_id, expected, &body).await
    );
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_message", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 公开访客接口 011、013～017、027、030
// ---------------------------------------------------------------------------
pub async fn create_public_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<ConversationCreate>,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let existing_key = visitor_key_for(&state, &headers, site_id).await;
    let visitor_key = existing_key
        .clone()
        .unwrap_or_else(|| format!("ai-visitor-{}", Uuid::now_v7()));
    let principal = public_principal(site_id);
    let action = "ai_conversation.public.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v).into_response()),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let actor = access::public_actor(site_id, Some(visitor_key.clone()));
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_conversation",
        None,
        chat::create_conversation(
            &mut tx,
            &wctx,
            &actor,
            body.channel_id,
            body.subject.clone(),
            "013"
        )
        .await
    );
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_conversation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let mut resp = ApiOk::new(&req_id, data).into_response();
    if existing_key.is_none() {
        resp = with_visitor_cookie(resp, &visitor_key);
    }
    Ok(resp)
}

pub async fn send_public_message(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<MessageSend>,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, true).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    if visitor_key.is_none() {
        return Err(api_err(
            &req_id,
            ApiError::new(422, "12_014_CHAT_SCOPE", "访客会话不可访问"),
        ));
    }
    let actor = access::public_actor(site_id, visitor_key);
    match send_message_common(
        &state,
        SendHttp {
            req_id: &req_id,
            headers: &headers,
            principal: &principal,
            actor: &actor,
            conversation_id,
            code: "014",
            action: "ai_conversation.public.message",
            origin: "public",
        },
        body,
    )
    .await
    {
        Ok(ok) => Ok(ok.into_response()),
        Err(e) => Err(e),
    }
}

pub async fn read_public_messages(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(conversation_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let actor = access::public_actor(site_id, visitor_key);
    let params = parse_params(raw);
    let after = parse_after_param(&req_id, &params, "015", false)?;
    let limit = params
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(20);
    let data = query::read_messages(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        query::ReadReq {
            after,
            cursor: params.get("cursor").map(String::as_str),
            limit,
            code: "015",
        },
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(respond_list(&req_id, data))
}

pub async fn feedback_public(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<FeedbackCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, true).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let actor = access::public_actor(site_id, visitor_key);
    let action = "ai_feedback.public.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let conv: Option<Uuid> =
        sqlx::query_scalar("SELECT conversation_id FROM ai_message WHERE id = $1")
            .bind(body.message_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let Some(conv) = conv else {
        return Err(api_err(
            &req_id,
            ApiError::new(422, "12_016_ANSWER_INVALID", "回答不存在"),
        ));
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_feedback",
        None,
        chat::create_feedback(&mut tx, &wctx, &actor, conv, &body, "016").await
    );
    let id = data
        .get("feedback_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_feedback", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn handoff_public(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<HandoffReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, true).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let actor = access::public_actor(site_id, visitor_key);
    let action = "ai_handoff.public.request";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_handoff",
        None,
        chat::request_handoff(&mut tx, &wctx, &actor, conversation_id, &body.reason, "017").await
    );
    let id = data
        .get("handoff_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_handoff", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn inquiry_public(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<InquiryReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, true).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let actor = access::public_actor(site_id, visitor_key);
    let action = "ai_inquiry.public.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "cms_submission",
        None,
        chat::create_inquiry(&mut tx, &wctx, &actor, conversation_id, &body).await
    );
    let id = data
        .get("submission_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_submission", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn detail_public_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(conversation_id): Path<Uuid>,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let actor = access::public_actor(site_id, visitor_key);
    let data = query::conversation_detail(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        "030",
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(with_no_store(ApiOk::new(&req_id, data).into_response()))
}

pub async fn stream_public_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(conversation_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let visitor_key = visitor_key_for(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let actor = access::public_actor(site_id, visitor_key);
    let params = parse_params(raw);
    let after = parse_after_param(&req_id, &params, "027", true)?;
    let payload = query::stream_payload(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        after,
        "027",
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(sse_response(&req_id, payload))
}

// ---------------------------------------------------------------------------
// 客户中心接口 012、018～022、028、031
// ---------------------------------------------------------------------------
pub async fn create_portal_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ConversationCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let action = "ai_conversation.portal.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "portal");
    let actor = access::actor_from_principal(&principal);
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_conversation",
        None,
        chat::create_conversation(
            &mut tx,
            &wctx,
            &actor,
            body.channel_id,
            body.subject.clone(),
            "018"
        )
        .await
    );
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_conversation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn send_portal_message(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<MessageSend>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let actor = access::actor_from_principal(&principal);
    send_message_common(
        &state,
        SendHttp {
            req_id: &req_id,
            headers: &headers,
            principal: &principal,
            actor: &actor,
            conversation_id,
            code: "019",
            action: "ai_conversation.portal.message",
            origin: "portal",
        },
        body,
    )
    .await
}

pub async fn read_portal_messages(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let params = parse_params(raw);
    let after = parse_after_param(&req_id, &params, "020", false)?;
    let limit = params
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(20);
    let actor = access::actor_from_principal(&principal);
    let data = query::read_messages(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        query::ReadReq {
            after,
            cursor: params.get("cursor").map(String::as_str),
            limit,
            code: "020",
        },
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(respond_list(&req_id, data))
}

pub async fn feedback_portal(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<FeedbackCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let action = "ai_feedback.portal.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let conv: Option<Uuid> =
        sqlx::query_scalar("SELECT conversation_id FROM ai_message WHERE id = $1")
            .bind(body.message_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let Some(conv) = conv else {
        return Err(api_err(
            &req_id,
            ApiError::new(422, "12_021_ANSWER_INVALID", "回答不存在"),
        ));
    };
    let actor = access::actor_from_principal(&principal);
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "portal");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_feedback",
        None,
        chat::create_feedback(&mut tx, &wctx, &actor, conv, &body, "021").await
    );
    let id = data
        .get("feedback_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_feedback", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn handoff_portal(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<HandoffReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let action = "ai_handoff.portal.request";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let actor = access::actor_from_principal(&principal);
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "portal");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "ai_handoff",
        None,
        chat::request_handoff(&mut tx, &wctx, &actor, conversation_id, &body.reason, "022").await
    );
    let id = data
        .get("handoff_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ai_handoff", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn ticket_portal(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    ApiJson(body): ApiJson<TicketReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let action = "ai_ticket.portal.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "portal");
    let data = crate::svc_try!(
        state,
        tx,
        &req_id,
        principal,
        action,
        "svc_ticket",
        None,
        chat::create_ticket_from_chat(&mut tx, &wctx, conversation_id, &body).await
    );
    let id = data
        .get("ticket_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("svc_ticket", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn detail_portal_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let actor = access::actor_from_principal(&principal);
    let data = query::conversation_detail(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        "031",
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(with_no_store(ApiOk::new(&req_id, data).into_response()))
}

pub async fn stream_portal_conversation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(conversation_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    require_portal(&state, &req_id, &principal).await?;
    let params = parse_params(raw);
    let after = parse_after_param(&req_id, &params, "028", true)?;
    let actor = access::actor_from_principal(&principal);
    let payload = query::stream_payload(
        &state.pool,
        &principal,
        &actor,
        conversation_id,
        after,
        "028",
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(sse_response(&req_id, payload))
}

// ---------------------------------------------------------------------------
// 补口 088、091、092、093
// ---------------------------------------------------------------------------
pub async fn connections(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    let params = parse_params(raw);
    let active =
        match params.get("active") {
            None => None,
            Some(v) => Some(v.parse::<bool>().map_err(|_| {
                api_err(&req_id, ApiError::new(422, "12_088_FILTER", "active 非法"))
            })?),
        };
    let data = query::connections(
        &state.pool,
        &req_id,
        &principal,
        active,
        &params,
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(respond_list(&req_id, data))
}

pub async fn handoff_queue(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    let params = parse_params(raw);
    let data = query::handoff_queue(&state.pool, &req_id, &principal, &params, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(respond_list(&req_id, data))
}

pub async fn my_operations(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    let params = parse_params(raw);
    let data = query::my_operations(&state.pool, &req_id, &principal, &params, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(respond_list(&req_id, data))
}

pub async fn my_operation_detail(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(op_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let data = query::my_operation_detail(&state.pool, &req_id, &principal, op_id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn quota_warnings(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult {
    let req_id = ctx.request_id;
    let params = parse_params(raw);
    let data = query::quota_warnings(&state.pool, &req_id, &principal, &params, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// 使用占位避免未使用导入告警（保留 parse_query_uuid 供后续扩展）
#[allow(dead_code)]
fn _keep_helpers(params: &HashMap<String, String>) -> Result<Option<Uuid>, ApiErr> {
    parse_query_uuid(params, "unused", "12_000_FILTER")
}
