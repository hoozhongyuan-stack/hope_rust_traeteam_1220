use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::{ApiError, TargetObject};
use hope_iam::models::{
    AccessCheck, AssignHead, ContextSwitch, CreateAccount, CreateAssignment, CreateBinding,
    CreateDept, CreateEmployee, CreateHandover, CreatePosition, CreateRole, CreateRule, MeProfile,
    PositionRoles, ReasonReq, ReassignItem, ReparentDept, TransitionReq, UpdateDept,
    UpdateEmployee, UpdateRole,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, ApiQuery, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write, if_match, row_version_of,
    start_write,
};
use crate::state::AppState;
use crate::svc_try;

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
    let action = "org_dept.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_dept",
        None,
        hope_iam::create_dept(&mut tx, &wctx, &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_dept", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "org_dept", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"dept_id": id, "id": id, "row_version": rv}),
    ))
}

pub async fn update_dept(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdateDept>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let action = "org_dept.update";
    authorize_existing(&state, &req_id, &principal, "org_dept", id, "update").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_dept",
        Some(id),
        hope_iam::update_dept(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_dept", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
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
    let action = "org_dept.reparent";
    authorize_existing(&state, &req_id, &principal, "org_dept", id, "reparent").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_dept",
        Some(id),
        hope_iam::reparent_dept(&mut tx, &wctx, id, if_match(&headers), body.parent_id).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_dept", id)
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
    let action = "org_dept.head";
    authorize_existing(&state, &req_id, &principal, "org_dept", id, "head").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let head_id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_head",
        None,
        hope_iam::set_head(&mut tx, &wctx, id, &body).await
    );
    finish_write(
        &state, tx, &principal, action, &headers, "org_head", head_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "org_head", head_id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"head_id": head_id, "id": head_id, "row_version": rv}),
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
        entity_id: principal.entity_id,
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
    let action = "org_position.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_position",
        None,
        hope_iam::create_position(&mut tx, &wctx, &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_position", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "org_position", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"position_id": id, "id": id, "row_version": rv}),
    ))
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
    let action = "org_position.config_roles";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_position",
        id,
        "config_roles",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_position",
        Some(id),
        hope_iam::update_position_roles(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_position", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn transition_dept(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_dept", id, &act).await?;
    let action = format!("org_dept.transition:{act}");
    let payload = json!({
        "id": id,
        "action": act,
        "reason": body.reason,
        "evidence_ids": body.evidence_ids,
        "approval_id": body.approval_id
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "org_dept",
        Some(id),
        hope_iam::transition_dept(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason).await
    );
    finish_write(&state, tx, &principal, &action, &headers, "org_dept", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!(out)))
}

pub async fn transition_position(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_position", id, &act).await?;
    let action = format!("org_position.transition:{act}");
    let payload = json!({
        "id": id,
        "action": act,
        "reason": body.reason,
        "evidence_ids": body.evidence_ids,
        "approval_id": body.approval_id
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "org_position",
        Some(id),
        hope_iam::transition_position(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
            .await
    );
    finish_write(
        &state,
        tx,
        &principal,
        &action,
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
        entity_id: principal.entity_id,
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
    let action = "org_employee.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_employee",
        None,
        hope_iam::create_employee(&mut tx, &wctx, &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_employee", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "org_employee", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"employee_id": id, "id": id, "row_version": rv}),
    ))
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
    let action = "org_employee.update";
    authorize_existing(&state, &req_id, &principal, "org_employee", id, "update").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_employee",
        Some(id),
        hope_iam::update_employee(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_employee", id)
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
    let action = "org_employee.assignment";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_employee",
        employee_id,
        "assignment",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_assignment",
        None,
        hope_iam::create_assignment(&mut tx, &wctx, employee_id, &body).await
    );
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "org_assignment",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "org_assignment", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"assignment_id": id, "id": id, "row_version": rv}),
    ))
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
        entity_id: principal.entity_id,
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
    let action = "org_handover.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "org_handover",
        None,
        hope_iam::create_handover(&mut tx, &wctx, &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "org_handover", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "org_handover", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"handover_id": id, "id": id, "row_version": rv}),
    ))
}

pub async fn transition_handover(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_handover", id, &act).await?;
    let action = format!("org_handover.transition:{act}");
    let payload = json!({
        "id": id,
        "action": act,
        "reason": body.reason,
        "evidence_ids": body.evidence_ids,
        "approval_id": body.approval_id
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "org_handover",
        Some(id),
        hope_iam::transition_handover(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
            .await
    );
    finish_write(
        &state,
        tx,
        &principal,
        &action,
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
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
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
    let action = format!("org_handover_item.transition:{act}");
    let payload = json!({
        "id": id,
        "action": act,
        "reason": reason,
        "receiver_id": reassign.as_ref().map(|r| r.receiver_id)
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "org_handover_item",
        Some(id),
        hope_iam::transition_handover_item(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            reassign.as_ref(),
            &reason,
        )
        .await
    );
    finish_write(
        &state,
        tx,
        &principal,
        &action,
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
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "org_employee", id, &act).await?;
    let action = format!("org_employee.transition:{act}");
    let payload = json!({
        "id": id,
        "action": act,
        "reason": body.reason,
        "evidence_ids": body.evidence_ids,
        "approval_id": body.approval_id
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "org_employee",
        Some(id),
        hope_iam::transition_employee(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason)
            .await
    );
    finish_write(
        &state,
        tx,
        &principal,
        &action,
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
    let action = "iam_account.create";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "org_employee",
        employee_id,
        "account",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_account",
        None,
        hope_iam::create_account(
            &mut tx,
            &wctx,
            state.delivery.as_ref(),
            employee_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let account_id = data["account_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| api_err(&req_id, ApiError::internal("account id missing")))?;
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
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn reset_account(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(account_id): Path<Uuid>,
    ApiJson(body): ApiJson<ReasonReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let action = "iam_account.reset";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "iam_account",
        account_id,
        "reset",
    )
    .await?;
    let payload = json!({"account_id": account_id, "reason": body.reason});
    let mut tx = match start_write(&state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_account",
        Some(account_id),
        hope_iam::issue_reset_challenge(
            &mut tx,
            &wctx,
            state.delivery.as_ref(),
            account_id,
            if_match(&headers),
            &body.reason
        )
        .await
    );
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
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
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
    let action = "iam_account.disable";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "iam_account",
        account_id,
        "disable",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (out, revoked) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_account",
        Some(account_id),
        hope_iam::disable_account(&mut tx, &wctx, account_id, if_match(&headers), &body.reason)
            .await
    );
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
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "id": out.id,
            "state": out.state,
            "row_version": out.row_version,
            "action_code": out.action_code,
            "history_id": out.history_id,
            "revoked": revoked
        }),
    ))
}

/// API-09-051 登录账号·重开（SM0909-1-A07）：disabled → pending 并重新签发激活挑战。
pub async fn transition_account(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((account_id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    if act != "sm0909-1-a07" {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("09_051_STATE", "未定义状态动作"),
        ));
    }
    authorize_existing(&state, &req_id, &principal, "iam_account", account_id, &act).await?;
    let action = format!("iam_account.transition:{act}");
    let payload = json!({
        "id": account_id,
        "action": act,
        "reason": body.reason,
        "evidence_ids": body.evidence_ids,
        "approval_id": body.approval_id
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "iam_account",
        Some(account_id),
        hope_iam::reopen_account(
            &mut tx,
            &wctx,
            state.delivery.as_ref(),
            account_id,
            if_match(&headers),
            &body.reason,
            body.evidence_ids.as_deref(),
        )
        .await
    );
    finish_write(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        "iam_account",
        account_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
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
    let action = "iam_account.binding";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "iam_account",
        account_id,
        "binding",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let binding_id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_binding",
        None,
        hope_iam::create_binding(&mut tx, &wctx, account_id, if_match(&headers), &body).await
    );
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_binding",
        binding_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "iam_binding", binding_id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"binding_id": binding_id, "id": binding_id, "row_version": rv}),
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
        entity_id: principal.entity_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "iam_role", "create").await?;
    let action = "iam_role.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_role",
        None,
        hope_iam::create_role(&mut tx, &wctx, &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "iam_role", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "iam_role", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"role_id": id, "id": id, "row_version": rv}),
    ))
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
    let action = "iam_role.update";
    authorize_existing(&state, &req_id, &principal, "iam_role", id, "update").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_role",
        Some(id),
        hope_iam::update_role(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "iam_role", id)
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
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "iam_role", id, &act).await?;
    let action = format!("iam_role.transition:{act}");
    let payload = json!({
        "id": id,
        "action": act,
        "reason": body.reason,
        "evidence_ids": body.evidence_ids,
        "approval_id": body.approval_id
    });
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let out = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "iam_role",
        Some(id),
        hope_iam::transition_role(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason).await
    );
    finish_write(&state, tx, &principal, &action, &headers, "iam_role", id)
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
        entity_id: principal.entity_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "iam_rule", "create").await?;
    let action = "iam_rule.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_rule",
        None,
        hope_iam::create_rule(&mut tx, &wctx, &body).await
    );
    finish_write(&state, tx, &principal, action, &headers, "iam_rule", id)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let rv = row_version_of(&state, "iam_rule", id).await;
    Ok(ApiOk::new(
        &req_id,
        json!({"rule_id": id, "id": id, "row_version": rv}),
    ))
}

pub async fn access_check(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<AccessCheck>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let action = "access_check.execute";
    let tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(_) => {
            let now = state.now();
            let data = hope_iam::access_check(&state.pool, &principal, &req_id, &body, now)
                .await
                .map_err(|e| api_err(&req_id, e))?;
            return Ok(ApiOk::new(&req_id, data));
        }
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_account",
        Some(body.account_id),
        hope_iam::access_check(&state.pool, &principal, &req_id, &body, now).await
    );
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_account",
        body.account_id,
    )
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
    ApiJson(body): ApiJson<ReasonReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    let target = hope_iam::load_target(&state.pool, "session", session_id, now)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    if target.owner_account_id != Some(principal.account_id) {
        authorize_target(&state, &req_id, &principal, &target, "session", "revoke").await?;
    }
    let action = "session.revoke";
    let payload = json!({"session_id": session_id, "reason": body.reason});
    let mut tx = match start_write(&state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let revoked_at = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_session",
        Some(session_id),
        hope_iam::revoke_session(
            &mut tx,
            session_id,
            principal.account_id,
            if_match(&headers),
            &body.reason,
            now,
            &req_id
        )
        .await
    );
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_session",
        session_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "session_id": session_id,
            "revoked_at": hope_core::format_beijing(revoked_at)
        }),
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
    let now = state.now();
    if target_account != principal.account_id {
        let target = hope_iam::load_target(&state.pool, "iam_account", target_account, now)
            .await
            .map_err(|e| api_err(&req_id, e))?;
        hope_iam::authorize_or_deny(
            &state.pool,
            &req_id,
            &principal,
            &target,
            "session",
            "list",
            now,
        )
        .await
        .map_err(|e| api_err(&req_id, e))?;
    }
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
          AND s.epoch = a.auth_epoch AND s.mfa_verified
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
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<ContextSwitch>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    if principal.realm != hope_core::Realm::Customer {
        return Err(api_err(
            &req_id,
            ApiError::conflict("09_018_CONTEXT_DENIED", "空间未授权"),
        ));
    }
    let action = "portal.context_switch";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v).into_response()),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (data, new_token) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_member",
        Some(body.member_id),
        hope_iam::switch_context(&mut tx, &wctx, &body).await
    );
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_member",
        body.member_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    // 轮换后的新会话凭据只经安全 Cookie 下发（响应体不含令牌），旧会话令牌立即失效（B1-R07/R11）；
    // 新会话防伪值经响应头 X-CSRF-Token 返回，供前端轮换后立即恢复写操作（B1-FE-02）。
    let new_csrf = hope_iam::csrf_token_for(&new_token);
    let mut resp = ApiOk::new(&req_id, data).into_response();
    if let Ok(value) = axum::http::HeaderValue::from_str(&new_csrf) {
        resp.headers_mut().insert("x-csrf-token", value);
    }
    resp.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(crate::handlers::auth::with_cookie(resp, Some(&new_token)))
}

pub async fn me_profile(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<MeProfile>,
) -> ApiResult {
    let req_id = ctx.request_id;
    if principal.realm != hope_core::Realm::Customer {
        return Err(api_err(
            &req_id,
            ApiError::forbidden("仅当前客户本人可维护展示资料"),
        ));
    }
    let member_id = principal
        .member_id
        .ok_or_else(|| api_err(&req_id, ApiError::forbidden("缺少客户成员身份")))?;
    let action = "portal.me_profile";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "iam_member",
        Some(member_id),
        hope_iam::update_me_profile(&mut tx, &wctx, if_match(&headers), &body).await
    );
    finish_write(
        &state,
        tx,
        &principal,
        action,
        &headers,
        "iam_member",
        member_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
