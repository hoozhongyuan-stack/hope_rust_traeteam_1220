use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hope_core::response::ok_page;
use hope_core::{ApiError, Principal, Realm};
use hope_crm::models::{
    ChatMessageReq, CreateChatReq, PublicUploadComplete, PublicUploadInit, VisitorSessionReq,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, map_err};
use crate::extract::{ApiJson, ApiQuery, RequestCtx, extract_cookie, header_str};
use crate::handlers::{WriteStart, finish_write, if_match, start_write};
use crate::state::AppState;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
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

fn with_visitor_cookie(mut resp: Response, token: &str) -> Response {
    if let Ok(value) = axum::http::HeaderValue::from_str(&hope_crm::public::visitor_cookie(token)) {
        resp.headers_mut()
            .insert(axum::http::header::SET_COOKIE, value);
    }
    resp.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    resp
}

async fn verify_request(
    state: &AppState,
    req_id: &str,
    headers: &HeaderMap,
    require_origin: bool,
    require_published: bool,
) -> Result<Uuid, ApiErr> {
    hope_crm::public::verify_public_request(
        &state.pool,
        header_str(headers, "host"),
        header_str(headers, "origin"),
        header_str(headers, "referer"),
        require_origin,
        require_published,
    )
    .await
    .map_err(|e| api_err(req_id, e))
}

async fn visitor_auth(
    state: &AppState,
    headers: &HeaderMap,
    site_id: Uuid,
) -> Result<(Uuid, String, chrono::DateTime<chrono::Utc>), ApiError> {
    let token = extract_cookie(headers, hope_crm::public::VISITOR_COOKIE);
    hope_crm::public::authenticate_visitor(&state.pool, token.as_deref(), site_id, state.now())
        .await
}

// ---------------------------------------------------------------------------
// API-01-025 创建访客会话
// ---------------------------------------------------------------------------

pub async fn visitor_session(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<VisitorSessionReq>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, true, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let principal = public_principal(site_id);
    let action = "public.visitor_session";
    let mut tx = match start_write(&state, &principal, action, &headers, &body).await {
        Ok(WriteStart::Tx(tx)) => tx,
        Ok(WriteStart::Replay(v)) => {
            let session_id = v
                .get("id")
                .or_else(|| v.get("visitor_session_id"))
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
                .unwrap_or(Uuid::nil());
            let mut rtx = match state.pool.begin().await {
                Ok(t) => t,
                Err(e) => return ApiErr::new(&req_id, ApiError::internal(e)).into_response(),
            };
            match hope_crm::public::rotate_visitor_token(&mut rtx, session_id, site_id, state.now())
                .await
            {
                Ok(Some((expires_at, token))) => {
                    if let Err(e) = rtx.commit().await {
                        return ApiErr::new(&req_id, ApiError::internal(e)).into_response();
                    }
                    let resp = ApiOk::new(
                        &req_id,
                        json!({"expires_at": hope_core::format_beijing(expires_at)}),
                    )
                    .into_response();
                    return with_visitor_cookie(resp, &token);
                }
                Ok(None) => {
                    return ApiErr::new(
                        &req_id,
                        ApiError::new(401, "VISITOR_SESSION_REQUIRED", "访客会话不可用"),
                    )
                    .into_response();
                }
                Err(e) => return ApiErr::new(&req_id, e).into_response(),
            }
        }
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let (session_id, expires_at, token) =
        match hope_crm::public::create_visitor_session(&mut tx, &wctx, site_id, &body).await {
            Ok(v) => v,
            Err(e) => {
                let _ = tx.rollback().await;
                return ApiErr::new(&req_id, e).into_response();
            }
        };
    if let Err(e) = finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "cms_visitor_session",
        session_id,
    )
    .await
    {
        return ApiErr::new(&req_id, e).into_response();
    }
    let resp = ApiOk::new(
        &req_id,
        json!({"expires_at": hope_core::format_beijing(expires_at)}),
    )
    .into_response();
    with_visitor_cookie(resp, &token)
}

// ---------------------------------------------------------------------------
// API-01-002 站内搜索
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    keyword: Option<String>,
    kind: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
}

pub async fn search(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiQuery(q): ApiQuery<SearchQuery>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, false, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let keyword = q.keyword.unwrap_or_default();
    let now = state.now();
    match hope_crm::public::public_search(
        &state.pool,
        site_id,
        &keyword,
        q.kind.as_deref(),
        q.cursor.as_deref(),
        q.limit,
        now,
    )
    .await
    {
        Ok((items, page)) => {
            let envelope = ok_page(&req_id, json!({"items": items}), page);
            (StatusCode::OK, axum::Json(envelope)).into_response()
        }
        Err(e) => ApiErr::new(&req_id, e).into_response(),
    }
}

// ---------------------------------------------------------------------------
// API-01-006/007/008/029/024 公开咨询会话与消息（024 登记 REST 轮询降级）
// ---------------------------------------------------------------------------

pub async fn create_chat(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<CreateChatReq>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, true, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let principal = public_principal(site_id);
    let action = "public.chat_create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body).await {
        Ok(WriteStart::Tx(tx)) => tx,
        Ok(WriteStart::Replay(v)) => {
            let id = v
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok());
            let mode = if v.get("state").and_then(Value::as_str) == Some("closed") {
                "closed"
            } else {
                "human"
            };
            return ApiOk::new(&req_id, json!({"chat_id": id, "mode": mode})).into_response();
        }
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let (chat_id, mode) =
        match hope_crm::public::create_chat(&mut tx, &wctx, site_id, &visitor_key, &body).await {
            Ok(v) => v,
            Err(e) => {
                let _ = tx.rollback().await;
                return ApiErr::new(&req_id, e).into_response();
            }
        };
    if let Err(e) = finish_write(
        &state, tx, &principal, action, &headers, "cms_chat", chat_id,
    )
    .await
    {
        return ApiErr::new(&req_id, e).into_response();
    }
    ApiOk::new(&req_id, json!({"chat_id": chat_id, "mode": mode})).into_response()
}

pub async fn chat_message(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
    ApiJson(body): ApiJson<ChatMessageReq>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, true, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let principal = public_principal(site_id);
    let action = format!("public.chat_message:{chat_id}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body).await {
        Ok(WriteStart::Tx(tx)) => tx,
        Ok(WriteStart::Replay(v)) => {
            let seq = v.get("seq").cloned().unwrap_or(json!(0));
            let state_now: Option<String> =
                sqlx::query_scalar("SELECT state FROM cms_chat WHERE id = $1")
                    .bind(chat_id)
                    .fetch_optional(&state.pool)
                    .await
                    .ok()
                    .flatten();
            let mode = if state_now.as_deref() == Some("closed") {
                "closed"
            } else {
                "human"
            };
            return ApiOk::new(&req_id, json!({"seq": seq, "mode": mode})).into_response();
        }
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let (line_id, seq, mode) = match hope_crm::public::append_chat_message(
        &mut tx,
        &wctx,
        site_id,
        &visitor_key,
        chat_id,
        &body,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return ApiErr::new(&req_id, e).into_response();
        }
    };
    if let Err(e) = finish_write(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        "cms_chat_line",
        line_id,
    )
    .await
    {
        return ApiErr::new(&req_id, e).into_response();
    }
    ApiOk::new(&req_id, json!({"seq": seq, "mode": mode})).into_response()
}

#[derive(Debug, Deserialize)]
pub struct ChatMessagesQuery {
    after_seq: Option<i64>,
    cursor: Option<String>,
    limit: Option<i64>,
}

pub async fn chat_messages(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
    ApiQuery(q): ApiQuery<ChatMessagesQuery>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, false, false).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(_) => {
            return ApiErr::new(
                &req_id,
                ApiError::state_conflict("01_008_CHAT_SCOPE", "会话不可访问"),
            )
            .into_response();
        }
    };
    match hope_crm::public::chat_messages(
        &state.pool,
        site_id,
        &visitor_key,
        chat_id,
        q.after_seq,
        q.cursor.as_deref(),
        q.limit,
    )
    .await
    {
        Ok((items, page)) => {
            let envelope = ok_page(&req_id, json!({"items": items}), page);
            (StatusCode::OK, axum::Json(envelope)).into_response()
        }
        Err(e) => ApiErr::new(&req_id, e).into_response(),
    }
}

pub async fn chat_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, false, false).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(_) => {
            return ApiErr::new(&req_id, ApiError::new(401, "01_029_SESSION", "会话不可用"))
                .into_response();
        }
    };
    match hope_crm::public::chat_version(&state.pool, site_id, &visitor_key, chat_id).await {
        Ok(data) => ApiOk::new(&req_id, data).into_response(),
        Err(_) => {
            ApiErr::new(&req_id, ApiError::new(401, "01_029_SESSION", "会话不可用")).into_response()
        }
    }
}

/// API-01-024 WebSocket：B2 如实降级为 REST 轮询（API-01-008），不伪造 101 成功。
pub async fn chat_socket(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(chat_id): Path<Uuid>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, false, false).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(_) => {
            return ApiErr::new(
                &req_id,
                ApiError::new(401, "01_024_SESSION", "访客会话失效"),
            )
            .into_response();
        }
    };
    if hope_crm::public::chat_version(&state.pool, site_id, &visitor_key, chat_id)
        .await
        .is_err()
    {
        return ApiErr::new(
            &req_id,
            ApiError::new(401, "01_024_SESSION", "访客会话失效"),
        )
        .into_response();
    }
    (
        StatusCode::UPGRADE_REQUIRED,
        axum::Json(json!({
            "request_id": req_id,
            "code": "01_024_REST_POLLING",
            "message": "WebSocket 未启用（B2 降级）：请使用 GET /api/v1/public/chats/{id}/messages 轮询",
            "status": "error",
            "data": null
        })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// API-01-026/027/028 访客附件
// ---------------------------------------------------------------------------

pub async fn upload_init(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<PublicUploadInit>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, true, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let principal = public_principal(site_id);
    let action = "public.upload_init";
    let mut tx = match start_write(&state, &principal, action, &headers, &body).await {
        Ok(WriteStart::Tx(tx)) => tx,
        Ok(WriteStart::Replay(v)) => {
            let id = v
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok());
            let expires = match id {
                Some(id) => sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>(
                    "SELECT expires_at FROM sys_upload WHERE id = $1",
                )
                .bind(id)
                .fetch_optional(&state.pool)
                .await
                .ok()
                .flatten()
                .map(hope_core::format_beijing)
                .unwrap_or_default(),
                None => String::new(),
            };
            return ApiOk::new(
                &req_id,
                json!({
                    "id": id,
                    "url": id.map(|i| format!("/api/v1/public/uploads/{i}/complete")),
                    "expires_at": expires
                }),
            )
            .into_response();
        }
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let (upload_id, url, expires_at) =
        match hope_crm::public::public_upload_init(&mut tx, &wctx, site_id, &visitor_key, &body)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                let _ = tx.rollback().await;
                return ApiErr::new(&req_id, e).into_response();
            }
        };
    if let Err(e) = finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "sys_upload",
        upload_id,
    )
    .await
    {
        return ApiErr::new(&req_id, e).into_response();
    }
    ApiOk::new(
        &req_id,
        json!({"id": upload_id, "url": url, "expires_at": hope_core::format_beijing(expires_at)}),
    )
    .into_response()
}

pub async fn upload_complete(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
    ApiJson(body): ApiJson<PublicUploadComplete>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, true, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let principal = public_principal(site_id);
    let action = "public.upload_complete";
    let mut tx = match start_write(&state, &principal, action, &headers, &body).await {
        Ok(WriteStart::Tx(tx)) => tx,
        Ok(WriteStart::Replay(v)) => {
            let file_id = v
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok());
            return ApiOk::new(&req_id, json!({"file_id": file_id, "status": "ready"}))
                .into_response();
        }
        Err(e) => return ApiErr::new(&req_id, e).into_response(),
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "public");
    let (file_id, status) = match hope_crm::public::public_upload_complete(
        &mut tx,
        &wctx,
        site_id,
        &visitor_key,
        upload_id,
        if_match(&headers),
        &body,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return ApiErr::new(&req_id, e).into_response();
        }
    };
    if let Err(e) = finish_write(
        &state, tx, &principal, action, &headers, "sys_file", file_id,
    )
    .await
    {
        return ApiErr::new(&req_id, e).into_response();
    }
    ApiOk::new(&req_id, json!({"file_id": file_id, "status": status})).into_response()
}

pub async fn upload_result(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(upload_id): Path<Uuid>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, false, false).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (_sid, visitor_key, _exp) = match visitor_auth(&state, &headers, site_id).await {
        Ok(v) => v,
        Err(_) => {
            return ApiErr::new(&req_id, ApiError::new(422, "01_028_FILE", "会话不可用"))
                .into_response();
        }
    };
    match hope_crm::public::public_upload_result(&state.pool, site_id, &visitor_key, upload_id)
        .await
    {
        Ok(data) => ApiOk::new(&req_id, data).into_response(),
        Err(e) => ApiErr::new(&req_id, e).into_response(),
    }
}

// ---------------------------------------------------------------------------
// G05：公开 301/302 跳转执行（最小补充）
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RedirectQuery {
    path: Option<String>,
}

pub async fn redirect(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiQuery(q): ApiQuery<RedirectQuery>,
) -> Response {
    let req_id = ctx.request_id.clone();
    let site_id = match verify_request(&state, &req_id, &headers, false, true).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let path = q.path.unwrap_or_default();
    match hope_crm::public::resolve_redirect(&state.pool, site_id, &path, state.now()).await {
        Ok((code, target)) => {
            let status = if code == 302 {
                StatusCode::FOUND
            } else {
                StatusCode::MOVED_PERMANENTLY
            };
            let mut resp = (status, ()).into_response();
            if let Ok(v) = axum::http::HeaderValue::from_str(&target) {
                resp.headers_mut().insert(axum::http::header::LOCATION, v);
            }
            resp.headers_mut().insert(
                axum::http::header::CACHE_CONTROL,
                axum::http::HeaderValue::from_static("no-store"),
            );
            resp
        }
        Err(e) => ApiErr::new(&req_id, e).into_response(),
    }
}
