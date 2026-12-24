use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, TargetObject};
use hope_iam::models::{
    AccessCheck, AssignHead, ContextSwitch, CreateAccount, CreateAssignment, CreateBinding,
    CreateDept, CreateEmployee, CreateHandover, CreatePosition, CreateRole, CreateRule, MeProfile,
    PositionRoles, ReassignItem, ReparentDept, TransitionReq, UpdateEmployee, UpdateRole,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, ApiQuery, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write, if_match, start_write,
};
use crate::state::AppState;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

#[derive(Debug, Deserialize)]
pub struct SessionsQuery {
    account_id: Option<Uuid>,
    limit: Option<i64>,
}

// ---------------------------------------------------------------------------
// 部门 / 岗位
// ---------------------------------------------------------------------------

pub async fn create_dept(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateDept>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "org_dept",
        id: Uuid::nil(),
        entity_id: body.entity_id,
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "org_dept", "create").await?;
    let mut tx = match start_write(&state, &principal, "org_dept.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_dept(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_dept.create",
        &headers,
        "org_dept",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"dept_id": id, "id": id})))
}

pub async fn reparent_dept(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ReparentDept>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "org_dept", id, "reparent").await?;
    let mut tx = match start_write(&state, &principal, "org_dept.reparent", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) =
        hope_iam::reparent_dept(&mut tx, &wctx, id, if_match(&headers), body.parent_id)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_dept.reparent",
        &headers,
        "org_dept",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "parent_id": body.parent_id, "row_version": version}),
    ))
}

pub async fn set_head(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<AssignHead>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "org_dept", id, "head").await?;
    let mut tx = match start_write(&state, &principal, "org_dept.head", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let head_id = hope_iam::set_head(&mut tx, &wctx, id, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_dept.head",
        &headers,
        "org_head",
        head_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"head_id": head_id, "id": head_id}),
    ))
}

pub async fn create_position(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreatePosition>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "org_position",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "org_position",
        "create",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "org_position.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_position(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_position.create",
        &headers,
        "org_position",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"position_id": id, "id": id})))
}

pub async fn position_roles(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PositionRoles>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_position",
        id,
        "config_roles",
    )
    .await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "org_position.config_roles",
        &headers,
        &body,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_iam::update_position_roles(&mut tx, &wctx, id, if_match(&headers), &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_position.config_roles",
        &headers,
        "org_position",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn transition_dept(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_dept", id, &act).await?;
    let mut tx = match start_write(&state, &principal, "org_dept.transition", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = hope_iam::transition_dept(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_dept.transition",
        &headers,
        "org_dept",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

pub async fn transition_position(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_position", id, &act).await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "org_position.transition",
        &headers,
        &body,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out =
        hope_iam::transition_position(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_position.transition",
        &headers,
        "org_position",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

// ---------------------------------------------------------------------------
// 员工 / 任职 / 交接
// ---------------------------------------------------------------------------

pub async fn create_employee(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateEmployee>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "org_employee",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "org_employee",
        "create",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "org_employee.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_employee(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_employee.create",
        &headers,
        "org_employee",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"employee_id": id, "id": id})))
}

pub async fn update_employee(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdateEmployee>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "org_employee", id, "update").await?;
    let mut tx = match start_write(&state, &principal, "org_employee.update", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = hope_iam::update_employee(&mut tx, &wctx, id, if_match(&headers), &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_employee.update",
        &headers,
        "org_employee",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
}

pub async fn create_assignment(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(employee_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateAssignment>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_employee",
        employee_id,
        "assignment",
    )
    .await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "org_employee.assignment",
        &headers,
        &body,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_assignment(&mut tx, &wctx, employee_id, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_employee.assignment",
        &headers,
        "org_assignment",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"assignment_id": id, "id": id})))
}

pub async fn create_handover(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateHandover>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "org_handover",
        id: Uuid::nil(),
        owner_employee_id: Some(body.employee_id),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "org_handover",
        "create",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "org_handover.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_handover(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_handover.create",
        &headers,
        "org_handover",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"handover_id": id, "id": id})))
}

pub async fn transition_handover(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_handover", id, &act).await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "org_handover.transition",
        &headers,
        &body,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out =
        hope_iam::transition_handover(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_handover.transition",
        &headers,
        "org_handover",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

pub async fn transition_handover_item(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_handover_item", id, &act).await?;
    let (reassign, reason): (Option<ReassignItem>, String) = if act.ends_with("a03") {
        let parsed: ReassignItem = serde_json::from_value(body)
            .map_err(|e| api_err(&req_id, ApiError::bad_request(format!("请求体非法: {e}"))))?;
        let reason = parsed.reason.clone();
        (Some(parsed), reason)
    } else {
        let parsed: TransitionReq = serde_json::from_value(body)
            .map_err(|e| api_err(&req_id, ApiError::bad_request(format!("请求体非法: {e}"))))?;
        (None, parsed.reason)
    };
    let payload = json!({"id": id, "action": act, "reason": reason, "receiver_id": reassign.as_ref().map(|r| r.receiver_id)});
    let mut tx = match start_write(
        &state,
        &principal,
        "org_handover_item.transition",
        &headers,
        &payload,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = hope_iam::transition_handover_item(
        &mut tx,
        &wctx,
        id,
        &act,
        if_match(&headers),
        reassign.as_ref(),
        &reason,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_handover_item.transition",
        &headers,
        "org_handover_item",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

pub async fn transition_employee(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_employee", id, &act).await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "org_employee.transition",
        &headers,
        &body,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out =
        hope_iam::transition_employee(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "org_employee.transition",
        &headers,
        "org_employee",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

// ---------------------------------------------------------------------------
// 账号 / 角色 / 绑定 / 规则
// ---------------------------------------------------------------------------

pub async fn create_account(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(employee_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateAccount>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_employee",
        employee_id,
        "account",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "iam_account.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (account_id, expires_at) = hope_iam::create_account(&mut tx, &wctx, employee_id, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_account.create",
        &headers,
        "iam_account",
        account_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "account_id": account_id,
            "id": account_id,
            "expires_at": hope_core::format_beijing(expires_at)
        }),
    ))
}

pub async fn reset_account(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(account_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "iam_account",
        account_id,
        "reset",
    )
    .await?;
    let payload = json!({"account_id": account_id});
    let mut tx = match start_write(&state, &principal, "iam_account.reset", &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (challenge_id, expires_at) = hope_iam::issue_reset_challenge(&mut tx, &wctx, account_id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_account.reset",
        &headers,
        "iam_account",
        account_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "account_id": account_id,
            "challenge_id": challenge_id,
            "expires_at": hope_core::format_beijing(expires_at)
        }),
    ))
}

pub async fn disable_account(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(account_id): Path<Uuid>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "iam_account",
        account_id,
        "disable",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "iam_account.disable", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out =
        hope_iam::disable_account(&mut tx, &wctx, account_id, if_match(&headers), &body.reason)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_account.disable",
        &headers,
        "iam_account",
        account_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

pub async fn create_binding(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(account_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateBinding>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "iam_account",
        account_id,
        "binding",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "iam_account.binding", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let binding_id =
        hope_iam::create_binding(&mut tx, &wctx, account_id, if_match(&headers), &body)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_account.binding",
        &headers,
        "iam_binding",
        binding_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"binding_id": binding_id, "id": binding_id}),
    ))
}

pub async fn create_role(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateRole>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "iam_role",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "iam_role", "create").await?;
    let mut tx = match start_write(&state, &principal, "iam_role.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_role(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_role.create",
        &headers,
        "iam_role",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"role_id": id, "id": id})))
}

pub async fn update_role(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdateRole>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "iam_role", id, "update").await?;
    let mut tx = match start_write(&state, &principal, "iam_role.update", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = hope_iam::update_role(&mut tx, &wctx, id, if_match(&headers), &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_role.update",
        &headers,
        "iam_role",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
}

pub async fn transition_role(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "iam_role", id, &act).await?;
    let mut tx = match start_write(&state, &principal, "iam_role.transition", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = hope_iam::transition_role(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_role.transition",
        &headers,
        "iam_role",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

pub async fn create_rule(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateRule>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "iam_rule",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "iam_rule", "create").await?;
    let mut tx = match start_write(&state, &principal, "iam_rule.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_rule(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "iam_rule.create",
        &headers,
        "iam_rule",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"rule_id": id, "id": id})))
}

pub async fn access_check(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<AccessCheck>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let data = hope_iam::access_check(&state.pool, &principal, &req_id, &body, now)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 会话 / 客户空间 / 本人资料
// ---------------------------------------------------------------------------

pub async fn revoke_session(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(session_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let owner: Option<Uuid> =
        sqlx::query_scalar("SELECT account_id FROM iam_session WHERE id = $1")
            .bind(session_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let Some(owner) = owner else {
        return Err(api_err(&req_id, ApiError::not_found()));
    };
    if owner != principal.account_id {
        authorize_existing(&state, &req_id, &principal, "iam_account", owner, "revoke").await?;
    }
    let now = state.now();
    let payload = json!({"session_id": session_id});
    let mut tx = match start_write(&state, &principal, "session.revoke", &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    sqlx::query(
        "UPDATE iam_session SET revoked_at = $2, updated_at = $2, row_version = row_version + 1 WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(session_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    hope_iam::write_audit(
        &mut tx,
        &wctx,
        "session.revoke",
        "iam_session",
        Some(session_id),
        Some(json!({"revoked": false})),
        Some(json!({"revoked": true, "owner_account_id": owner})),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "session.revoke",
        &headers,
        "iam_session",
        session_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"session_id": session_id, "revoked": true}),
    ))
}

pub async fn list_sessions(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    ApiQuery(query): ApiQuery<SessionsQuery>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target_account = query.account_id.unwrap_or(principal.account_id);
    if target_account != principal.account_id {
        authorize_existing(
            &state,
            &req_id,
            &principal,
            "iam_account",
            target_account,
            "list",
        )
        .await?;
    }
    let now = state.now();
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let rows = sqlx::query_as::<
        _,
        (
            Uuid,
            Option<String>,
            chrono::DateTime<chrono::Utc>,
            chrono::DateTime<chrono::Utc>,
            i64,
        ),
    >(
        r#"
        SELECT s.id, s.device, s.last_seen_at, s.expires_at, s.row_version
        FROM iam_session s JOIN iam_account a ON a.id = s.account_id
        WHERE s.account_id = $1 AND s.revoked_at IS NULL AND s.expires_at > $2
          AND s.epoch = a.auth_epoch
        ORDER BY s.last_seen_at DESC, s.id DESC
        LIMIT $3
        "#,
    )
    .bind(target_account)
    .bind(now)
    .bind(limit)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, device, last_seen, expires, rv)| {
            json!({
                "id": id,
                "device": device.unwrap_or_default(),
                "last_seen_at": hope_core::format_beijing(last_seen),
                "expires_at": hope_core::format_beijing(expires),
                "current": id == principal.session_id,
                "row_version": rv
            })
        })
        .collect();
    Ok(ApiOk::new(&req_id, json!({"items": items})))
}

pub async fn contexts(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let items = hope_iam::contexts(&state.pool, &principal, now)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"items": items})))
}

pub async fn switch_context(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ContextSwitch>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let data = hope_iam::switch_context(&state.pool, &req_id, &principal, &body, now)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn me_profile(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<MeProfile>,
) -> ApiResult {
    let req_id = ctx.request_id;
    if principal.realm != hope_core::Realm::Staff {
        return Err(api_err(
            &req_id,
            ApiError::forbidden("客户账号暂不支持修改展示资料"),
        ));
    }
    let emp_id = principal
        .employee_id
        .ok_or_else(|| api_err(&req_id, ApiError::not_found()))?;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_employee",
        emp_id,
        "update",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "portal.me_profile", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_iam::update_me_profile(&mut tx, &wctx, if_match(&headers), &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "portal.me_profile",
        &headers,
        "org_employee",
        emp_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
