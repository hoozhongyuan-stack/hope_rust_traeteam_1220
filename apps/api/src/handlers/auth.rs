use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use hope_core::{ApiError, Principal, Realm};
use hope_iam::models::CompletePassword;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx, header_str};
use crate::handlers::{WriteStart, finish_write, start_write};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginReq {
    realm: String,
    login: String,
    password: String,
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

    let data = json!({
        "account_id": result.account_id,
        "session_id": result.session_id,
        "realm": result.realm,
        "site_id": result.site_id,
        "expires_at": result.expires_at,
        "authenticated": result.authenticated,
        "csrf_token": result.csrf_token,
    });
    let envelope = hope_core::response::ok(&req_id, data);
    let cookie = format!(
        "hope_session={}; HttpOnly; SameSite=Lax; Path=/",
        result.session_token
    );
    let mut response = Json(envelope).into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    Ok(response)
}

pub async fn logout(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
) -> ApiResult {
    let now = state.now();
    hope_iam::logout(
        &state.pool,
        principal.session_id,
        principal.account_id,
        now,
        &ctx.request_id,
    )
    .await
    .map_err(|e| map_err(&ctx.request_id, e))?;
    Ok(ApiOk::new(&ctx.request_id, json!({"logged_out": true})))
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
            ApiError::invalid_field("challenge_id", "验证请求不存在"),
        ));
    };
    let principal = dummy_principal(account_id);
    let mut tx = match start_write(
        &state,
        &principal,
        "auth.password.complete",
        &headers,
        &body,
    )
    .await
    .map_err(|e| map_err(&req_id, e))?
    {
        WriteStart::Replay(value) => return Ok(ApiOk::new(&req_id, value)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_iam::complete_password(&mut tx, &wctx, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "auth.password.complete",
        &headers,
        "iam_account",
        account_id,
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
