use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hope_core::response::{Page, ok_page};
use hope_core::{ApiError, Principal, Realm, TargetObject};
use hope_knowledge::models::*;
use hope_knowledge::query::{self, SearchReq};
use hope_knowledge::service;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx, extract_cookie, header_str};
use crate::handlers::{WriteStart, authorize_target, finish_write_snapshot, if_match, start_write};
use crate::state::AppState;

fn kb_target(principal: &Principal, id: Uuid) -> TargetObject {
    TargetObject {
        resource: "kb",
        id,
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        customer_id: principal.customer_id,
        ..Default::default()
    }
}

fn require_if_match(headers: &HeaderMap) -> Result<i64, ApiErr> {
    let raw = if_match(headers).ok_or_else(|| ApiErr::new("", ApiError::version_required()))?;
    let trimmed = raw.trim().trim_matches('"').trim();
    let value: i64 = trimmed.parse().map_err(|_| {
        ApiErr::new(
            "",
            ApiError::invalid_field("If-Match", "If-Match 须为正整数版本号"),
        )
    })?;
    if value < 1 {
        return Err(ApiErr::new(
            "",
            ApiError::invalid_field("If-Match", "If-Match 须为正整数版本号"),
        ));
    }
    Ok(value)
}

fn id_of(data: &Value, keys: &[&str]) -> Uuid {
    for k in keys {
        if let Some(id) = data
            .get(*k)
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
        {
            return id;
        }
    }
    Uuid::nil()
}

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

fn parse_params(raw: Option<String>) -> HashMap<String, String> {
    serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default()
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
        display_name: "public".into(),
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

async fn optional_visitor_key(
    state: &AppState,
    headers: &HeaderMap,
    site_id: Uuid,
) -> Option<String> {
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

async fn require_portal(state: &AppState, principal: &Principal) -> Result<(), ApiErr> {
    if principal.realm != Realm::Customer {
        return Err(api_err("", ApiError::forbidden("客户会话专属接口")));
    }
    let Some(customer_id) = principal.customer_id else {
        return Err(api_err("", ApiError::forbidden("当前账号未绑定客户企业")));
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
    .map_err(|e| api_err("", ApiError::internal(e)))?;
    let Some((member_id,)) = member else {
        return Err(api_err("", ApiError::forbidden("客户成员无效或已过期")));
    };
    if let Some(site_id) = principal.site_id {
        let site_ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM iam_member_site WHERE member_id = $1 AND site_id = $2 AND starts_at <= $3 AND (ends_at IS NULL OR ends_at > $3))",
        )
        .bind(member_id)
        .bind(site_id)
        .bind(now)
        .fetch_one(&state.pool)
        .await
        .map_err(|e| api_err("", ApiError::internal(e)))?;
        if !site_ok {
            return Err(api_err("", ApiError::forbidden("当前站点未授权该客户成员")));
        }
        let site: Option<(String, Option<chrono::DateTime<chrono::Utc>>, Value)> =
            sqlx::query_as("SELECT status, deleted_at, portal_policy FROM cms_site WHERE id = $1")
                .bind(site_id)
                .fetch_optional(&state.pool)
                .await
                .map_err(|e| api_err("", ApiError::internal(e)))?;
        let Some((status, deleted_at, policy)) = site else {
            return Err(api_err("", ApiError::forbidden("站点不可用")));
        };
        let disabled = deleted_at.is_some() || matches!(status.as_str(), "disabled" | "recycled");
        let portal_off = policy
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|v| !v);
        if disabled || portal_off {
            return Err(api_err("", ApiError::forbidden("当前站点未开放客户门户")));
        }
    }
    let customer: Option<(String, Option<chrono::DateTime<chrono::Utc>>, String)> =
        sqlx::query_as("SELECT lifecycle, deleted_at, cooperation FROM crm_customer WHERE id = $1")
            .bind(customer_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err("", ApiError::internal(e)))?;
    let Some((lifecycle, deleted_at, cooperation)) = customer else {
        return Err(api_err("", ApiError::forbidden("客户企业不可用")));
    };
    if deleted_at.is_some() || lifecycle == "disabled" || cooperation == "ended" {
        return Err(api_err("", ApiError::forbidden("客户企业已停用")));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 写：001～011、020、021、069
// ---------------------------------------------------------------------------
pub async fn create_space(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<SpaceCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, Uuid::nil()),
        "kb",
        "api.11.001",
    )
    .await?;
    let action = "kb_space.create";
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
        req_id,
        principal,
        action,
        "kb_space",
        None,
        service::create_space(&mut tx, &wctx, &body).await
    );
    let sid = id_of(&data, &["space_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_space", sid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_folder(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(space_id): Path<Uuid>,
    ApiJson(body): ApiJson<FolderCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, space_id),
        "kb",
        "api.11.002",
    )
    .await?;
    let action = "kb_folder.create";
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
        req_id,
        principal,
        action,
        "kb_folder",
        None,
        service::create_folder(&mut tx, &wctx, space_id, expected, &body).await
    );
    let fid = id_of(&data, &["folder_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_folder", fid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_policy(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(space_id): Path<Uuid>,
    ApiJson(body): ApiJson<PolicyCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, space_id),
        "kb",
        "api.11.003",
    )
    .await?;
    let action = "kb_access.create";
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
        req_id,
        principal,
        action,
        "kb_access",
        None,
        service::create_policy(&mut tx, &wctx, space_id, expected, &body).await
    );
    let pid = id_of(&data, &["policy_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_access", pid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_entry(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<EntryCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, Uuid::nil()),
        "kb",
        "api.11.004",
    )
    .await?;
    let action = "kb_entry.create";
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
        req_id,
        principal,
        action,
        "kb_entry",
        None,
        service::create_entry(&mut tx, &wctx, &body).await
    );
    let eid = id_of(&data, &["entry_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_entry", eid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_revision(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(entry_id): Path<Uuid>,
    ApiJson(body): ApiJson<RevisionCreate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, entry_id),
        "kb",
        "api.11.005",
    )
    .await?;
    let action = "kb_revision.create";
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
        req_id,
        principal,
        action,
        "kb_revision",
        None,
        service::create_revision(&mut tx, &wctx, entry_id, expected, &body).await
    );
    let rid = id_of(&data, &["revision_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_revision", rid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_ticket_draft(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<TicketDraftReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, Uuid::nil()),
        "kb",
        "api.11.006",
    )
    .await?;
    let action = "kb_entry.ticket_draft";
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
        req_id,
        principal,
        action,
        "kb_entry",
        None,
        service::create_ticket_draft(&mut tx, &wctx, &body).await
    );
    let eid = id_of(&data, &["entry_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_entry", eid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_import(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ImportReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, Uuid::nil()),
        "kb",
        "api.11.007",
    )
    .await?;
    let action = "kb_import.create";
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
        req_id,
        principal,
        action,
        "kb_import_item",
        None,
        service::create_import(&mut tx, &wctx, &body).await
    );
    let mut oid = Uuid::nil();
    if let Some(id) = data
        .get("items")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|v| v.get("item_id"))
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
    {
        oid = id;
    }
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_import_item", oid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn submit_revision(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(revision_id): Path<Uuid>,
    ApiJson(body): ApiJson<SubmitReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, revision_id),
        "kb",
        "api.11.008",
    )
    .await?;
    let action = "kb_revision.submit";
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
        req_id,
        principal,
        action,
        "kb_revision",
        Some(revision_id),
        service::submit_revision(&mut tx, &wctx, revision_id, expected, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_revision", revision_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn publish_revision(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(revision_id): Path<Uuid>,
    ApiJson(body): ApiJson<PublishReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, revision_id),
        "kb",
        "api.11.009",
    )
    .await?;
    let action = "kb_revision.publish";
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
        req_id,
        principal,
        action,
        "kb_revision",
        Some(revision_id),
        service::publish_revision(&mut tx, &wctx, revision_id, expected, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_revision", revision_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn revoke_publication(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(publication_id): Path<Uuid>,
    ApiJson(body): ApiJson<RevokeReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, publication_id),
        "kb",
        "api.11.010",
    )
    .await?;
    let action = "kb_publication.revoke";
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
        req_id,
        principal,
        action,
        "kb_publication",
        Some(publication_id),
        service::revoke_publication(&mut tx, &wctx, publication_id, expected, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_publication", publication_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn resolve_feedback(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(feedback_id): Path<Uuid>,
    ApiJson(body): ApiJson<ResolveFeedbackReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, feedback_id),
        "kb",
        "api.11.011",
    )
    .await?;
    let action = "kb_feedback.resolve";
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
        req_id,
        principal,
        action,
        "kb_feedback",
        Some(feedback_id),
        service::resolve_feedback(&mut tx, &wctx, feedback_id, expected, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_feedback", feedback_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn patch_space(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(space_id): Path<Uuid>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, space_id),
        "kb",
        "api.11.021",
    )
    .await?;
    let action = "kb_space.patch";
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
        req_id,
        principal,
        action,
        "kb_space",
        Some(space_id),
        service::patch_space(&mut tx, &wctx, space_id, expected, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_space", space_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn toggle_favorite(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(entry_id): Path<Uuid>,
    ApiJson(body): ApiJson<FavoriteReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, entry_id),
        "kb",
        "api.11.069",
    )
    .await?;
    let now = state.now();
    let readable = query::staff_entry_visible(&state.pool, &principal, entry_id, now)
        .await
        .map_err(|e| api_err(&req_id, e))?
        .is_some();
    let action = "kb_favorite.toggle";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = crate::svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "kb_favorite",
        Some(entry_id),
        service::set_favorite(
            &mut tx,
            &wctx,
            entry_id,
            Some(expected),
            body.favorite,
            readable
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_favorite", entry_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 动作：022～040
// ---------------------------------------------------------------------------
fn action_permission(resource: &str, act: &str) -> Option<&'static str> {
    Some(match (resource, act) {
        ("kb-space", "sm1101-1-a01") => "api.11.022",
        ("kb-space", "sm1101-1-a02") => "api.11.023",
        ("kb-entry", "sm1103-1-a01") => "api.11.024",
        ("kb-entry", "sm1103-1-a02") => "api.11.025",
        ("kb-entry", "sm1103-1-a03") => "api.11.026",
        ("kb-entry", "sm1103-1-a06") => "api.11.027",
        ("kb-revision", "sm1104-1-a03") => "api.11.028",
        ("kb-revision", "sm1104-1-a04") => "api.11.029",
        ("kb-revision", "sm1104-1-a05") => "api.11.030",
        ("kb-attachment", "sm1105-1-a03") => "api.11.031",
        ("kb-attachment", "sm1105-1-a05") => "api.11.032",
        ("kb-publication", "sm1108-1-a03") => "api.11.033",
        ("kb-review", "sm1109-1-a01") => "api.11.034",
        ("kb-review", "sm1109-1-a02") => "api.11.035",
        ("kb-review", "sm1109-1-a03") => "api.11.036",
        ("kb-import-item", "sm1110-1-a04") => "api.11.037",
        ("kb-import-item", "sm1110-1-a06") => "api.11.038",
        ("kb-embedding", "sm1113-1-a01") => "api.11.039",
        ("kb-feedback", "sm1116-1-a01") => "api.11.040",
        _ => return None,
    })
}

struct ActionCall {
    resource: &'static str,
    id: Uuid,
    act: String,
    body: ActionReq,
}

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
    let expected = require_if_match(&headers)?;
    let act = act.to_ascii_lowercase();
    let Some(perm) = action_permission(resource, &act) else {
        return Err(api_err(&req_id, ApiError::not_found()));
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, id),
        "kb",
        perm,
    )
    .await?;
    let action = format!("{resource}.{act}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body)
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
        req_id,
        principal,
        &action,
        resource,
        Some(id),
        service::action(&mut tx, &wctx, resource, id, &act, expected, &body).await
    );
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

macro_rules! action_handler {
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

action_handler!(action_space, "kb-space");
action_handler!(action_entry, "kb-entry");
action_handler!(action_revision, "kb-revision");
action_handler!(action_attachment, "kb-attachment");
action_handler!(action_publication, "kb-publication");
action_handler!(action_review, "kb-review");
action_handler!(action_import_item, "kb-import-item");
action_handler!(action_embedding, "kb-embedding");
action_handler!(action_feedback, "kb-feedback");

// ---------------------------------------------------------------------------
// 读与检索
// ---------------------------------------------------------------------------
pub async fn public_search(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let params = parse_params(raw);
    let visitor_key = optional_visitor_key(&state, &headers, site_id).await;
    let query_s = params.get("query").cloned();
    let (data, has_more, next_cursor) = query::search(
        &state.pool,
        SearchReq {
            prefix: "11_012",
            query: query_s.as_deref(),
            params: &params,
            site_id: Some(site_id),
            visitor_key: visitor_key.as_deref(),
            principal: None,
            audience: "public",
        },
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let page = Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(axum::Json(ok_page(&req_id, data, page)).into_response())
}

pub async fn public_read(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(revision_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let visitor_key = optional_visitor_key(&state, &headers, site_id).await;
    let out = query::read_public(
        &state.pool,
        site_id,
        revision_id,
        visitor_key.as_deref(),
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, out.data))
}

pub async fn public_feedback(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<FeedbackReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, true).await?;
    let visitor_key = optional_visitor_key(&state, &headers, site_id).await;
    let principal = public_principal(site_id);
    let action = "kb_feedback.public.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let usage_ctx = UsageCtx {
        account_id: None,
        visitor_key: visitor_key.clone(),
        customer_id: None,
        site_id: Some(site_id),
    };
    let res = crate::svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "kb_feedback",
        None,
        service::create_feedback(&mut tx, &wctx, &body, &usage_ctx).await
    );
    let fid = id_of(&res, &["feedback_id", "id"]);
    let data = json!({"feedback_id": fid});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_feedback", fid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn portal_search(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    require_portal(&state, &principal)
        .await
        .map_err(|e| ApiErr::new(&req_id, e.error))?;
    let params = parse_params(raw);
    let query_s = params.get("query").cloned();
    let (data, has_more, next_cursor) = query::search(
        &state.pool,
        SearchReq {
            prefix: "11_015",
            query: query_s.as_deref(),
            params: &params,
            site_id: principal.site_id,
            visitor_key: None,
            principal: Some(&principal),
            audience: "portal",
        },
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let page = Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(axum::Json(ok_page(&req_id, data, page)).into_response())
}

pub async fn portal_read(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(revision_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &principal)
        .await
        .map_err(|e| ApiErr::new(&req_id, e.error))?;
    let out = query::read_portal(&state.pool, &principal, revision_id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, out.data))
}

pub async fn portal_feedback(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<FeedbackReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_portal(&state, &principal)
        .await
        .map_err(|e| ApiErr::new(&req_id, e.error))?;
    let action = "kb_feedback.portal.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "portal");
    let usage_ctx = UsageCtx {
        account_id: Some(principal.account_id),
        visitor_key: None,
        customer_id: principal.customer_id,
        site_id: principal.site_id,
    };
    let res = crate::svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "kb_feedback",
        None,
        service::create_feedback(&mut tx, &wctx, &body, &usage_ctx).await
    );
    let fid = id_of(&res, &["feedback_id", "id"]);
    let data = json!({"feedback_id": fid});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_feedback", fid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn staff_search(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    query::authorize_kb(&state.pool, &req_id, &principal, "api.11.018", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let params = parse_params(raw);
    let query_s = params.get("query").cloned();
    let (data, has_more, next_cursor) = query::search(
        &state.pool,
        SearchReq {
            prefix: "11_018",
            query: query_s.as_deref(),
            params: &params,
            site_id: principal.site_id,
            visitor_key: None,
            principal: Some(&principal),
            audience: "staff",
        },
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let page = Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(axum::Json(ok_page(&req_id, data, page)).into_response())
}

pub async fn staff_read(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(revision_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    query::authorize_kb(&state.pool, &req_id, &principal, "api.11.019", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let out = query::read_staff(&state.pool, &principal, revision_id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, out.data))
}

/// API-11-055 读取知识空间详情（单 Path 参数；不与通用双参数记录详情混用）。
pub async fn read_space(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(space_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let data = query::get_record(
        &state.pool,
        &req_id,
        &principal,
        "kb-space",
        space_id,
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn staff_feedback(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<FeedbackReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &kb_target(&principal, Uuid::nil()),
        "kb",
        "api.11.020",
    )
    .await?;
    let action = "kb_feedback.staff.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let usage_ctx = UsageCtx {
        account_id: Some(principal.account_id),
        visitor_key: None,
        customer_id: None,
        site_id: principal.site_id,
    };
    let res = crate::svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "kb_feedback",
        None,
        service::create_feedback(&mut tx, &wctx, &body, &usage_ctx).await
    );
    let fid = id_of(&res, &["feedback_id", "id"]);
    let data = json!({"feedback_id": fid});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("kb_feedback", fid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn editor_view(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(revision_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    query::authorize_kb(&state.pool, &req_id, &principal, "api.11.072", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let data = query::editor_view(&state.pool, &principal, revision_id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn my_favorites(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let params = parse_params(raw);
    let (items, has_more, next_cursor, total) =
        query::my_favorites(&state.pool, &req_id, &principal, &params, state.now())
            .await
            .map_err(|e| api_err(&req_id, e))?;
    let page = Page {
        has_more,
        next_cursor,
        total: Some(total),
    };
    Ok(axum::Json(ok_page(&req_id, json!({"items": items}), page)).into_response())
}

pub async fn embedding_generations(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    query::authorize_kb(&state.pool, &req_id, &principal, "api.11.071", state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let params = parse_params(raw);
    for k in params.keys() {
        if !matches!(k.as_str(), "model_id" | "cursor" | "limit") {
            return Err(api_err(
                &req_id,
                ApiError::invalid_field("filter", "不支持的筛选参数"),
            ));
        }
    }
    if let Some(m) = params.get("model_id") {
        let Ok(mid) = Uuid::parse_str(m.trim()) else {
            return Err(api_err(
                &req_id,
                ApiError::new(404, "11_071_MODEL_HIDDEN", "模型不存在或不可见"),
            ));
        };
        let ok: Option<i32> = sqlx::query_scalar("SELECT 1 FROM ai_model WHERE id = $1")
            .bind(mid)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
        if ok.is_none() {
            return Err(api_err(
                &req_id,
                ApiError::new(404, "11_071_MODEL_HIDDEN", "模型不存在或不可见"),
            ));
        }
    }
    // 语义索引范围外（未建 kb_embedding / pgvector）：如实返回空候选集，不伪造代次
    let page = Page {
        has_more: false,
        next_cursor: None,
        total: None,
    };
    Ok(axum::Json(ok_page(&req_id, json!({"items": []}), page)).into_response())
}

static DL_RATE: LazyLock<Mutex<HashMap<String, Vec<Instant>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn allow_download(key: &str) -> bool {
    let mut map = DL_RATE.lock().unwrap_or_else(|p| p.into_inner());
    let now = Instant::now();
    let entry = map.entry(key.to_string()).or_default();
    entry.retain(|t| now.duration_since(*t).as_secs() < 60);
    if entry.len() >= 20 {
        return false;
    }
    entry.push(now);
    if map.len() > 4096 {
        map.retain(|_, v| !v.is_empty());
    }
    true
}

fn rfc5987(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'.' | b'_' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub async fn public_attachment(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(revision_id): Path<Uuid>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Response> {
    let req_id = ctx.request_id;
    let site_id = verify_public(&state, &req_id, &headers, false).await?;
    let params = parse_params(raw);
    let Some(fid_raw) = params.get("file_id") else {
        return Err(api_err(
            &req_id,
            ApiError::invalid_field("file_id", "缺少文件标识"),
        ));
    };
    let Ok(file_id) = Uuid::parse_str(fid_raw.trim()) else {
        return Err(api_err(
            &req_id,
            ApiError::new(404, "11_070_FILE_HIDDEN", "附件不可用"),
        ));
    };
    let key = format!("{site_id}:{revision_id}:{file_id}");
    if !allow_download(&key) {
        return Err(api_err(
            &req_id,
            ApiError::new(429, "11_070_DOWNLOAD_LIMIT", "下载过于频繁"),
        ));
    }
    let Some(att) =
        query::load_public_attachment(&state.pool, site_id, revision_id, file_id, state.now())
            .await
            .map_err(|e| api_err(&req_id, e))?
    else {
        return Err(api_err(
            &req_id,
            ApiError::new(404, "11_070_FILE_HIDDEN", "附件不可用"),
        ));
    };
    let media = att
        .media_type
        .parse::<axum::http::HeaderValue>()
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    let disposition = format!("attachment; filename*=UTF-8''{}", rfc5987(&att.file_name));
    let actual_len = att.content.len();
    let mut resp = (StatusCode::OK, att.content).into_response();
    resp.headers_mut().insert(header::CONTENT_TYPE, media);
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    if let Ok(v) = HeaderValue::from_str(&actual_len.to_string()) {
        resp.headers_mut().insert(header::CONTENT_LENGTH, v);
    }
    resp.headers_mut().insert(
        "X-Content-Type-Options",
        HeaderValue::from_static("nosniff"),
    );
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}
