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
use crate::handlers::{WriteStart, fail_write, finish_write, start_write};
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

fn with_cookie(mut response: Response, token: Option<&str>) -> Response {
    if let Some(token) = token
        && let Ok(value) = HeaderValue::from_str(&session_cookie(token))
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

    // 成功响应遵循 API-09-008：challenge_id? / expires_at / authenticated；MFA 挑战完成前不下发会话 Cookie。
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
            "proof": result.proof,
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
    let tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
    {
        WriteStart::Replay(value) => return Ok(ApiOk::new(&req_id, value).into_response()),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let result = match hope_iam::verify_mfa(
        &state.pool,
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
            drop(tx);
            fail_write(
                &state,
                state
                    .pool
                    .begin()
                    .await
                    .map_err(|e| map_err(&req_id, ApiError::internal(e)))?,
                &principal,
                action,
                &headers,
            )
            .await;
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
) -> ApiResult {
    let req_id = ctx.request_id;
    let action = "auth.logout";
    let payload = json!({});
    let tx = match start_write(&state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| map_err(&req_id, e))?
    {
        WriteStart::Replay(value) => return Ok(ApiOk::new(&req_id, value)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    if let Err(e) = hope_iam::logout(
        &state.pool,
        principal.session_id,
        principal.account_id,
        now,
        &req_id,
    )
    .await
    {
        drop(tx);
        fail_write(
            &state,
            state
                .pool
                .begin()
                .await
                .map_err(|err| map_err(&req_id, ApiError::internal(err)))?,
            &principal,
            action,
            &headers,
        )
        .await;
        return Err(map_err(&req_id, e));
    }
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_session",
        principal.session_id,
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"revoked": true})))
}

pub async fn me(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
) -> ApiResult {
    let now = state.now();
    let data = hope_iam::me_view(&state.pool, &principal, now)
        .await
        .map_err(|e| map_err(&ctx.request_id, e))?;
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
    Ok(ApiOk::new(&req_id, data))
}
