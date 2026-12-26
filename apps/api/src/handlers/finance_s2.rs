//! B4 财务批次 S2：退款与开票（API-06-010/011/012/013/020/031/032/033/034 与 SM 补白名单尾码）。

use std::collections::HashMap;

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{ApiError, Principal};
use hope_finance::models::{ActionReq, BillApplyReq, InvoiceReq, RefundPaymentReq, RefundReq};
use hope_finance::portal::{
    PortalAction, authorize_portal_fin, portal_invoices as finance_portal_invoices,
};
use serde_json::{Value, json};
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

async fn authorize_child(
    state: &AppState,
    req_id: &str,
    principal: &Principal,
    base_resource: &'static str,
    base_id: Uuid,
    auth_resource: &'static str,
    auth_action: &str,
) -> ApiResult<()> {
    let now = state.now();
    let mut target = hope_iam::load_target(&state.pool, base_resource, base_id, now)
        .await
        .map_err(|e| map_err(req_id, e))?;
    target.resource = auth_resource;
    target.id = Uuid::nil();
    authorize_target(
        state,
        req_id,
        principal,
        &target,
        auth_resource,
        auth_action,
    )
    .await
}

/// API-06-010 申请退款。
pub async fn create_refund(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<RefundReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_claim",
        body.claim_id,
        "fin_refund",
        "create",
    )
    .await?;
    let action = "fin_refund.create";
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
        "fin_refund",
        None,
        hope_finance::refund::create_refund(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "refund_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_refund", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-011 登记/核实退款结果。
pub async fn register_refund_payment(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(refund_id): Path<Uuid>,
    ApiJson(body): ApiJson<RefundPaymentReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_refund",
        refund_id,
        "fin_refund_payment",
        "create",
    )
    .await?;
    let action = "fin_refund_payment.create";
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
        "fin_refund_payment",
        Some(refund_id),
        hope_finance::refund::register_refund_payment(
            &mut tx,
            &wctx,
            refund_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let id = id_from(&data, "payment_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_refund_payment", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-031 与 SM0615-1 补白名单尾码（a01/a04/a06/a07/a08）。
pub async fn transition_refund(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_refund", id, &act).await?;
    if !matches!(
        act.as_str(),
        "sm0615-1-a01" | "sm0615-1-a04" | "sm0615-1-a06" | "sm0615-1-a07" | "sm0615-1-a08"
    ) {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_031_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_refund.transition:{act}");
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
        "fin_refund",
        Some(id),
        hope_finance::refund::action_refund(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_refund", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-012 客户自助申请开票（客户门户）。
pub async fn portal_apply_invoice(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<BillApplyReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let member = authorize_portal_fin(
        &state.pool,
        &principal,
        PortalAction::ApplyInvoice,
        Some(body.entity_id),
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let action = "fin_bill_request.portal_create";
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
        "fin_bill_request",
        None,
        hope_finance::invoice::apply_invoice_request(&mut tx, &wctx, &member, &body).await
    );
    let id = id_from(&data, "request_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_bill_request", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-013 登记发票（正票/红票）。
pub async fn register_invoice(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(request_id): Path<Uuid>,
    ApiJson(body): ApiJson<InvoiceReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_bill_request",
        request_id,
        "fin_invoice",
        "create",
    )
    .await?;
    let action = "fin_invoice.create";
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
        "fin_invoice",
        None,
        hope_finance::invoice::register_invoice(
            &mut tx,
            &wctx,
            request_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let id = id_from(&data, "invoice_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_invoice", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-032/033/034 与 SM0617-1 补白名单尾码（a01/a04/a06）。
pub async fn transition_bill_request(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_bill_request", id, &act).await?;
    if !matches!(
        act.as_str(),
        "sm0617-1-a01"
            | "sm0617-1-a02"
            | "sm0617-1-a03"
            | "sm0617-1-a04"
            | "sm0617-1-a05"
            | "sm0617-1-a06"
    ) {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_034_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_bill_request.transition:{act}");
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
        "fin_bill_request",
        Some(id),
        hope_finance::invoice::action_bill_request(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            &body
        )
        .await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_bill_request", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// SM0619-1-A08 作废发票（红票作废后恢复原票状态）。
pub async fn transition_invoice(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_invoice", id, &act).await?;
    if act != "sm0619-1-a08" {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_013_STATE", "未知动作编码"),
        ));
    }
    let action = format!("fin_invoice.transition:{act}");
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
        "fin_invoice",
        Some(id),
        hope_finance::invoice::action_void_invoice(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            &body
        )
        .await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_invoice", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-020 客户查询已交付发票（范围脱敏、只读、no-store）。
pub async fn portal_invoices(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw_query): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let now = state.now();
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
    let contract_id = match params.get("contract_id").map(|s| s.trim()) {
        Some(v) if !v.is_empty() => Some(
            Uuid::parse_str(v)
                .map_err(|_| api_err(&req_id, ApiError::new(422, "06_020_BUYER", "非当前购方")))?,
        ),
        _ => None,
    };
    let member = authorize_portal_fin(
        &state.pool,
        &principal,
        PortalAction::QueryInvoices,
        None,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let limit = match params.get("limit").map(|s| s.trim()) {
        Some(v) if !v.is_empty() => Some(v.parse::<i64>().map_err(|_| {
            api_err(
                &req_id,
                ApiError::new(422, "06_020_FILTER", "limit 需在 1..=100"),
            )
        })?),
        _ => None,
    };
    let (items, page) = finance_portal_invoices(
        &state.pool,
        &principal,
        &member,
        contract_id,
        params.get("cursor").map(String::as_str),
        limit,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let envelope = ok_page(&req_id, json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}
