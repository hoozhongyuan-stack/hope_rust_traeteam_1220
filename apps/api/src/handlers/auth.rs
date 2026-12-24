use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use hope_core::{ApiError, Principal, Realm};
use hope_iam::models::{CompletePassword, VerifyMfa};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx, header_str};
use crate::handlers::{WriteStart, fail_write, finish_write, finish_write_snapshot, start_write};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginReq {
    realm: String,
    login: String,
    password: String,
}

fn session_cookie(token: &str) -> String {
    format!("hope_session={token}; HttpOnly; Secure; SameSite=Lax; Path=/")
}

pub(crate) fn with_cookie(mut response: Response, token: Option<&str>) -> Response {
    if let Some(token) = token
        && let Ok(value) = HeaderValue::from_str(&session_cookie(token))
    {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

/// B1-FE-03：注销响应清除会话 Cookie（与签发时同 Path/HttpOnly/Secure/SameSite，Max-Age=0）。
pub(crate) fn clear_cookie(mut response: Response) -> Response {
    if let Ok(value) =
        HeaderValue::from_str("hope_session=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0")
    {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

pub async fn login(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LoginReq>,
) -> Result<Response, ApiErr> {
    let req_id = ctx.request_id;
    let realm = match body.realm.as_str() {
        "staff" => Realm::Staff,
        "customer" => Realm::Customer,
        _ => {
            return Err(map_err(
                &req_id,
                ApiError::invalid_field("realm", "realm 仅允许 staff 或 customer"),
            ));
        }
    };
    let site_header = match header_str(&headers, "X-Site-ID") {
        Some(raw) if !raw.trim().is_empty() => Some(Uuid::parse_str(raw.trim()).map_err(|_| {
            map_err(
                &req_id,
                ApiError::invalid_field("X-Site-ID", "站点标识格式非法"),
            )
        })?),
        _ => None,
    };
    let device = header_str(&headers, "User-Agent");
    let now = state.now();
    let result = hope_iam::login(
        &state.pool,
        &state.config,
        state.delivery.as_ref(),
        now,
        hope_iam::LoginAttempt {
            realm,
            login: &body.login,
            password: &body.password,
            site_id: site_header,
            trace_key: &req_id,
            device,
        },
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;

    // 成功响应遵循 API-09-008：challenge_id? / expires_at / authenticated；MFA 挑战完成前不下发会话 Cookie，
    // 且一次性凭据仅经带外投递送达本人，不随响应返回（B1-R01）。
    let data = if result.authenticated {
        json!({
            "account_id": result.account_id,
            "session_id": result.session_id,
            "realm": result.realm,
            "site_id": result.site_id,
            "expires_at": result.expires_at,
            "authenticated": true,
            "csrf_token": result.csrf_token,
        })
    } else {
        json!({
            "account_id": result.account_id,
            "realm": result.realm,
            "site_id": result.site_id,
            "challenge_id": result.challenge_id,
            "expires_at": result.expires_at,
            "authenticated": false,
        })
    };
    let envelope = hope_core::response::ok(&req_id, data);
    let response = with_cookie(
        Json(envelope).into_response(),
        if result.authenticated {
            result.session_token.as_deref()
        } else {
            None
        },
    );
    Ok(response)
}

/// API-09-009 完成二次验证：成功后签发会话 Cookie，挑战一次性失效。
pub async fn verify_mfa(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<VerifyMfa>,
) -> Result<Response, ApiErr> {
    let req_id = ctx.request_id;
    let account_id: Option<Uuid> =
        sqlx::query_scalar("SELECT account_id FROM iam_challenge WHERE id = $1")
            .bind(body.challenge_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| map_err(&req_id, ApiError::internal(e)))?;
    let Some(account_id) = account_id else {
        return Err(map_err(
            &req_id,
            ApiError::conflict("09_009_CHALLENGE_INVALID", "验证失败或已失效"),
        ));
    };
    let principal = dummy_principal(account_id);
    let action = "auth.login.mfa";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
    {
        WriteStart::Replay(value) => return Ok(ApiOk::new(&req_id, value).into_response()),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    // 业务写入（会话签发、挑战消费、审计）与幂等凭据在同一事务提交（B1-R07）。
    let result = match hope_iam::verify_mfa(
        &mut tx,
        &state.config,
        now,
        body.challenge_id,
        &body.proof,
        &req_id,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            // 失败尝试次数与幂等失败标记同事务提交，不被错误回滚。
            fail_write(&state, tx, &principal, action, &headers).await;
            return Err(map_err(&req_id, e));
        }
    };
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_account",
        account_id,
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    let envelope = hope_core::response::ok(
        &req_id,
        json!({
            "session_id": result.session_id,
            "expires_at": result.expires_at,
            "csrf_token": result.csrf_token,
            "account_id": result.account_id,
            "realm": result.realm,
            "site_id": result.site_id,
            "authenticated": true
        }),
    );
    let response = with_cookie(Json(envelope).into_response(), Some(&result.session_token));
    Ok(response)
}

pub async fn logout(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
) -> Result<Response, ApiErr> {
    let req_id = ctx.request_id;
    let action = "auth.logout";
    let payload = json!({});
    let mut tx = match start_write(&state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| map_err(&req_id, e))?
    {
        WriteStart::Replay(value) => {
            return Ok(clear_cookie(ApiOk::new(&req_id, value).into_response()));
        }
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    // 注销与幂等凭据同事务提交（B1-R07），审计带实体/客户范围（B1-R05）。
    if let Err(e) = hope_iam::logout(&mut tx, &principal, now, &req_id).await {
        fail_write(&state, tx, &principal, action, &headers).await;
        return Err(map_err(&req_id, e));
    }
    let data = json!({"revoked": true});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("iam_session", principal.session_id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    // B1-FE-03：注销成功同时撤销会话并清除浏览器 Cookie。
    Ok(clear_cookie(ApiOk::new(&req_id, data).into_response()))
}

/// API-09-032 获取本站会话防伪值：仅当前有效会话可取，返回 `csrf` 与到期时间，不缓存（B1-FE-02）。
pub async fn csrf(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
) -> Result<Response, ApiErr> {
    let req_id = ctx.request_id;
    let session_err = || map_err(&req_id, ApiError::new(401, "09_032_SESSION", "会话失效"));
    let Some(token) = crate::extract::extract_token(&headers) else {
        return Err(session_err());
    };
    let now = state.now();
    let principal = match hope_iam::authenticate(&state.pool, &token, now).await {
        Ok(p) => p,
        Err(_) => return Err(session_err()),
    };
    let expires_at: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM iam_session WHERE id = $1")
            .bind(principal.session_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| map_err(&req_id, ApiError::internal(e)))?;
    let Some(expires_at) = expires_at else {
        return Err(session_err());
    };
    let envelope = hope_core::response::ok(
        &req_id,
        json!({
            "csrf": hope_iam::csrf_token_for(&token),
            "expires_at": hope_core::format_beijing(expires_at),
        }),
    );
    let mut resp = Json(envelope).into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

pub async fn me(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
) -> ApiResult {
    let now = state.now();
    let mut data = hope_iam::me_view(&state.pool, &principal, now)
        .await
        .map_err(|e| map_err(&ctx.request_id, e))?;
    // API-09-028：返回当前会话防伪值（B1-FE-02），与 GET /auth/csrf 同源一致。
    if let Some(token) = crate::extract::extract_token(&headers)
        && let Some(obj) = data.as_object_mut()
    {
        obj.insert("csrf".into(), json!(hope_iam::csrf_token_for(&token)));
    }
    Ok(ApiOk::new(&ctx.request_id, data))
}

fn dummy_principal(account_id: Uuid) -> Principal {
    Principal {
        account_id,
        realm: Realm::Staff,
        employee_id: None,
        customer_id: None,
        member_id: None,
        session_id: Uuid::nil(),
        site_id: None,
        entity_id: None,
        display_name: "self-service".into(),
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    }
}

/// API-09-026 兑换本站客户会话（B1-R15）：委托 iam 处理器，保持入口路径。
pub async fn exchange_site_code(
    state: State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    body: ApiJson<hope_iam::models::SiteCodeExchange>,
) -> Result<Response, ApiErr> {
    crate::handlers::iam::exchange_site_code(state, ctx, headers, body).await
}

pub async fn complete_password(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    ApiJson(body): ApiJson<CompletePassword>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let account_id: Option<Uuid> =
        sqlx::query_scalar("SELECT account_id FROM iam_challenge WHERE id = $1")
            .bind(body.challenge_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| map_err(&req_id, ApiError::internal(e)))?;
    let Some(account_id) = account_id else {
        return Err(map_err(
            &req_id,
            ApiError::state_conflict("09_012_RESET_INVALID", "失效或不匹配"),
        ));
    };
    let principal = dummy_principal(account_id);
    let action = "auth.password.complete";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
    {
        WriteStart::Replay(value) => return Ok(ApiOk::new(&req_id, value)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let result = hope_iam::complete_password(&mut tx, &wctx, &body).await;
    let data = match result {
        Ok(v) => v,
        Err(e) => {
            if e.code == "09_012_RESET_INVALID" {
                // 凭据错误/失效：提交 attempts 递增等失败副作用并登记幂等失败。
                fail_write(&state, tx, &principal, action, &headers).await;
            }
            return Err(map_err(&req_id, e));
        }
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("iam_account", account_id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
