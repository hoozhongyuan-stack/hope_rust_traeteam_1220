//! B4 财务批次 S3：对账与账单中心（API-06-014～018、035～039；API-06-019 按 TBD-89 维持 404）。

use std::collections::HashMap;

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{ApiError, TargetObject};
use hope_finance::models::{ActionReq, ConfirmReq, CreateStatementReq, DisputeReq};
use hope_finance::portal::{PortalAction, authorize_portal_fin};
use serde_json::Value;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write_snapshot, if_match, start_write,
};
use crate::state::AppState;
use crate::svc_try;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

fn id_from(data: &Value, key: &str) -> Uuid {
    data.get(key)
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil())
}

/// API-06-014 生成对账单（含替代草稿）。
pub async fn create_statement(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateStatementReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "fin_statement",
        id: Uuid::nil(),
        entity_id: Some(body.entity_id),
        customer_id: Some(body.customer_id),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "fin_statement",
        "create",
    )
    .await?;
    let action = "fin_statement.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "fin_statement",
        None,
        hope_finance::statement::create_statement(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "statement_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_statement", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-035/036/037 对账单人工流转（a01 定版发布、a03 解决异议、a05/a06/a07 替代旧版）。
pub async fn transition_statement(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_statement", id, &act).await?;
    if !matches!(
        act.as_str(),
        "sm0621-1-a01" | "sm0621-1-a03" | "sm0621-1-a05" | "sm0621-1-a06" | "sm0621-1-a07"
    ) {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_035_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_statement.transition:{act}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "fin_statement",
        Some(id),
        hope_finance::statement::action_statement(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            &body
        )
        .await
    );
    let out_id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_statement", out_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-038/039 账单异议人工流转（a01 接办、a02 解决）。
pub async fn transition_dispute(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_dispute", id, &act).await?;
    if !matches!(act.as_str(), "sm0623-1-a01" | "sm0623-1-a02") {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_038_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_dispute.transition:{act}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "fin_dispute",
        Some(id),
        hope_finance::statement::action_dispute(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            &body
        )
        .await
    );
    let out_id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_dispute", out_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-015 客户账单清单（仅已发布及历史公开版本，no-store 由门户中间件附加）。
pub async fn portal_statements(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw_query): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let now = state.now();
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
    let member = authorize_portal_fin(
        &state.pool,
        &principal,
        PortalAction::QueryStatements,
        None,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let limit = match params.get("limit").map(|s| s.trim()) {
        Some(v) if !v.is_empty() => Some(v.parse::<i64>().map_err(|_| {
            api_err(
                &req_id,
                ApiError::invalid_field("limit", "limit 需在 1..=100"),
            )
        })?),
        _ => None,
    };
    let query = hope_finance::statement::StatementQuery {
        entity_id: params.get("entity_id").map(String::as_str),
        starts_on: params.get("starts_on").map(String::as_str),
        ends_on: params.get("ends_on").map(String::as_str),
        cursor: params.get("cursor").map(String::as_str),
        limit,
    };
    let (items, page) =
        hope_finance::statement::portal_statements(&state.pool, &principal, &member, &query, now)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    let envelope = ok_page(&req_id, serde_json::json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}

/// API-06-016 客户查阅对账明细。
pub async fn portal_statement_detail(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let member = authorize_portal_fin(
        &state.pool,
        &principal,
        PortalAction::ReadStatement,
        None,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let data =
        hope_finance::statement::portal_statement_detail(&state.pool, &principal, &member, id, now)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-017 客户提交对账异议。
pub async fn portal_create_dispute(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<DisputeReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let member = hope_finance::statement::authorize_portal_statement_action(
        &state.pool,
        &principal,
        id,
        PortalAction::CreateDispute,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let action = "fin_dispute.portal_create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "portal");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "fin_dispute",
        None,
        hope_finance::statement::portal_create_dispute(
            &mut tx,
            &state.pool,
            &wctx,
            &member,
            id,
            if_match(&headers),
            &body
        )
        .await
    );
    let out_id = id_from(&data, "dispute_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_dispute", out_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-018 客户确认对账单。
pub async fn portal_confirm_statement(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ConfirmReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let member = hope_finance::statement::authorize_portal_statement_action(
        &state.pool,
        &principal,
        id,
        PortalAction::ConfirmStatement,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let action = "fin_statement.portal_confirm";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "portal");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "fin_statement",
        Some(id),
        hope_finance::statement::portal_confirm_statement(
            &mut tx,
            &state.pool,
            &wctx,
            &member,
            id,
            if_match(&headers),
            &body
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_statement", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
