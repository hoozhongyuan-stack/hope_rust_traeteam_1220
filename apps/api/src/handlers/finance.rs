//! B4 财务批次 S1：应收与收款核销（API-06-001～009、021～030）。
//! 写操作统一走 Idempotency-Key 首响应快照、If-Match 版本、逐对象鉴权与同事务审计脱敏。
//! 列表/详情由 `records` 通用路由经 `hope_finance::query` 提供。

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, Principal, TargetObject};
use hope_finance::models::{
    ActionReq, AdjustmentReq, AllocationReq, ClaimReq, CreatePlanReq, CreateUsageReq, DunningReq,
    ImportPrecheckReq, PeriodReq, ReceiptReq, ReversalReq,
};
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

fn first_id_from(data: &Value, key: &str) -> Uuid {
    data.get(key)
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil())
}

/// 子资源写操作鉴权：以路径/入参的目标对象解析范围属性，再按被授权资源与动作判定。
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

// ---------------------------------------------------------------------------
// 业务操作（API-06-001～009）
// ---------------------------------------------------------------------------

/// API-06-001 建立分期收款计划。
pub async fn create_plan(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreatePlanReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "ct_version",
        body.version_id,
        "fin_plan",
        "create",
    )
    .await?;
    let action = "fin_plan.create";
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
        "fin_plan",
        None,
        hope_finance::service::create_plan(&mut tx, &wctx, &body).await
    );
    let id = first_id_from(&data, "plan_ids");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_plan", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-002 登记浮动用量。
pub async fn create_usage(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateUsageReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "ct_line",
        body.line_id,
        "fin_usage",
        "create",
    )
    .await?;
    let action = "fin_usage.create";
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
        "fin_usage",
        None,
        hope_finance::service::create_usage(
            &mut tx,
            &wctx,
            &body,
            hope_finance::worker::auto_book_enabled()
        )
        .await
    );
    let id = id_from(&data, "usage_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_usage", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-003 调整应收或延期。
pub async fn adjust_receivable(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(ar_line_id): Path<Uuid>,
    ApiJson(body): ApiJson<AdjustmentReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_ar_line",
        ar_line_id,
        "fin_adjustment",
        "create",
    )
    .await?;
    let action = "fin_adjustment.create";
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
        "fin_adjustment",
        Some(ar_line_id),
        hope_finance::service::adjust_receivable(
            &mut tx,
            &wctx,
            ar_line_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let id = id_from(&data, "adjustment_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_adjustment", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-004 登记催收承诺。
pub async fn create_dunning(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(ar_id): Path<Uuid>,
    ApiJson(body): ApiJson<DunningReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_receivable",
        ar_id,
        "fin_dunning",
        "create",
    )
    .await?;
    let action = "fin_dunning.create";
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
        "fin_dunning",
        Some(ar_id),
        hope_finance::service::create_dunning(&mut tx, &wctx, ar_id, if_match(&headers), &body)
            .await
    );
    let id = id_from(&data, "contact_log_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_dunning", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-005 银行流水预检。
pub async fn precheck_import(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ImportPrecheckReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_bank_account",
        body.account_id,
        "fin_import",
        "precheck",
    )
    .await?;
    let action = "fin_import.precheck";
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
        "fin_import",
        None,
        hope_finance::ops::precheck_import(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "import_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_import", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-006 登记到账。
pub async fn create_receipt(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ReceiptReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_bank_account",
        body.account_id,
        "fin_receipt",
        "create",
    )
    .await?;
    let action = "fin_receipt.create";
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
        "fin_receipt",
        None,
        hope_finance::ops::create_receipt(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "receipt_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_receipt", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-007 申请到账认领。
pub async fn create_claim(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(receipt_id): Path<Uuid>,
    ApiJson(body): ApiJson<ClaimReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    // 认领提交时客户尚未与到账绑定：范围属性按入参客户及其负责人判定，
    // 防止销售为他客户到账提交认领（B4M6-57）。
    let now = state.now();
    let mut claim_target = hope_iam::load_target(&state.pool, "fin_receipt", receipt_id, now)
        .await
        .map_err(|e| map_err(&req_id, e))?;
    claim_target.customer_id = Some(body.customer_id);
    let cust_owner: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT owner_id FROM crm_customer WHERE id = $1")
            .bind(body.customer_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| map_err(&req_id, ApiError::internal(e)))?;
    if let Some(Some(owner)) = cust_owner {
        claim_target.owner_employee_id = Some(owner);
    }
    claim_target.resource = "fin_claim";
    claim_target.id = Uuid::nil();
    authorize_target(
        &state,
        &req_id,
        &principal,
        &claim_target,
        "fin_claim",
        "create",
    )
    .await?;
    let action = "fin_claim.create";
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
        "fin_claim",
        Some(receipt_id),
        hope_finance::ops::create_claim(&mut tx, &wctx, receipt_id, if_match(&headers), &body)
            .await
    );
    let id = id_from(&data, "claim_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_claim", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-008 分配核销资金。
pub async fn allocate_claim(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(claim_id): Path<Uuid>,
    ApiJson(body): ApiJson<AllocationReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_claim",
        claim_id,
        "fin_allocation",
        "allocate",
    )
    .await?;
    let action = "fin_allocation.allocate";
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
        "fin_allocation",
        Some(claim_id),
        hope_finance::ops::allocate_claim(&mut tx, &wctx, claim_id, if_match(&headers), &body)
            .await
    );
    let id = first_id_from(&data, "allocation_ids");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_allocation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-009 反核销。
pub async fn reverse_allocation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(original_id): Path<Uuid>,
    ApiJson(body): ApiJson<ReversalReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_child(
        &state,
        &req_id,
        &principal,
        "fin_allocation",
        original_id,
        "fin_allocation",
        "reverse_apply",
    )
    .await?;
    let action = "fin_allocation.reverse_apply";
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
        "fin_allocation",
        Some(original_id),
        hope_finance::ops::reverse_allocation(
            &mut tx,
            &wctx,
            original_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let id = id_from(&data, "reversal_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_allocation", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-021 新建财务期间。
pub async fn create_period(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<PeriodReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "fin_period",
        id: Uuid::nil(),
        entity_id: Some(body.entity_id),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "fin_period", "create").await?;
    let action = "fin_period.create";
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
        "fin_period",
        None,
        hope_finance::service::create_period(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("fin_period", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 人工流转（API-06-022～030）
// ---------------------------------------------------------------------------

/// API-06-022 财务期间 · 关账（SM0601-1-A01）。
pub async fn transition_period(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_period", id, &act).await?;
    if act != "sm0601-1-a01" {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_022_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_period.transition:{act}");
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
        "fin_period",
        Some(id),
        hope_finance::service::action_period_close(&mut tx, &wctx, id, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_period", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-023 分期收款计划 · 入账（SM0602-1-A01）。
pub async fn transition_plan_book(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_plan", id, &act).await?;
    if act != "sm0602-1-a01" {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_023_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_plan.transition:{act}");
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
        "fin_plan",
        Some(id),
        hope_finance::service::action_plan_book(&mut tx, &wctx, id, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_plan", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-06-024 分期收款计划 · 取消（SM0602-1-A02）。
pub async fn transition_plan_cancel(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "fin_plan", id, &act).await?;
    if act != "sm0602-1-a02" {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("06_024_STATE", "当前状态无适用边"),
        ));
    }
    let action = format!("fin_plan.transition:{act}");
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
        "fin_plan",
        Some(id),
        hope_finance::service::action_plan_cancel(&mut tx, &wctx, id, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("fin_plan", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

macro_rules! fin_action_handler {
    ($name:ident, $res:literal, $table:literal, $svc:path) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path((id, action_code)): Path<(Uuid, String)>,
            ApiJson(body): ApiJson<ActionReq>,
        ) -> ApiResult {
            let req_id = ctx.request_id;
            let act = action_code.to_ascii_lowercase();
            authorize_existing(&state, &req_id, &principal, $res, id, &act).await?;
            let action = format!("{}.transition:{act}", $table);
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
                $table,
                Some(id),
                $svc(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
            );
            finish_write_snapshot(
                &state,
                tx,
                &principal,
                &action,
                &headers,
                ($table, id),
                Some(&data),
            )
            .await
            .map_err(|e| api_err(&req_id, e))?;
            Ok(ApiOk::new(&req_id, data))
        }
    };
}

fin_action_handler!(
    transition_bank_account,
    "fin_bank_account",
    "fin_bank_account",
    hope_finance::service::action_bank_account
);
fin_action_handler!(
    transition_import,
    "fin_import",
    "fin_import",
    hope_finance::ops::action_import
);
fin_action_handler!(
    transition_claim,
    "fin_claim",
    "fin_claim",
    hope_finance::ops::action_claim
);
