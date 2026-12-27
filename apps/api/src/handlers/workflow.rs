//! B5 S1 模块 10 审批中心处理器（API-10-001～056）。

use std::collections::HashMap;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{ApiError, Principal, TargetObject};
use hope_workflow::query;
use hope_workflow::service::{
    self, CreateTemplateReq, CreateVersionReq, DecideReq, DelegationReq, PreviewReq, PublishReq,
    ReasonReq, RemindReq, RetryReq, RouteReq, SimulateReq, SubmitReq, SupplementReq, VerifyReq,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_target, finish_write_snapshot, if_match, record_rejection, start_write,
};
use crate::state::AppState;
use crate::svc_try;

fn self_target(resource: &'static str, principal: &Principal, id: Uuid) -> TargetObject {
    TargetObject {
        resource,
        id,
        owner_account_id: Some(principal.account_id),
        owner_employee_id: principal.employee_id,
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        customer_id: principal.customer_id,
        ..Default::default()
    }
}

fn require_if_match(headers: &HeaderMap) -> ApiResult<i64> {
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

/// API-10-001 创建审批模板
pub async fn create_template(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateTemplateReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = self_target("wf_template", &principal, Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_template",
        "create",
    )
    .await?;
    let action = "wf_template.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_template",
        None,
        service::create_template(&mut tx, &wctx, &body).await
    );
    let id = id_of(&data, &["template_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_template", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-002 编制流程版本
pub async fn create_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateVersionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_version", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_version",
        "create_version",
    )
    .await?;
    let action = "wf_version.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_version",
        None,
        service::create_version(&mut tx, &wctx, id, &body, expected).await
    );
    let vid = id_of(&data, &["version_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_version", vid),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-003 模拟审批
pub async fn simulate(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<SimulateReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_simulation", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_simulation",
        "simulate",
    )
    .await?;
    let action = "wf_simulation.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_simulation",
        None,
        service::simulate(&mut tx, &wctx, id, &body, expected).await
    );
    let sid = id_of(&data, &["simulation_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_simulation", sid),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-004 发布流程
pub async fn publish(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PublishReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_version", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_version",
        "publish",
    )
    .await?;
    let action = "wf_version.publish";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_version",
        Some(id),
        service::publish(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_version", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-005 预览审批路径
pub async fn preview(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<PreviewReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = self_target("wf_instance", &principal, Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "preview",
    )
    .await?;
    let action = "wf_instance.preview";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        None,
        service::preview(&mut tx, &wctx, &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", Uuid::nil()),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-006 提交审批
pub async fn submit(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<SubmitReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = self_target("wf_instance", &principal, Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "submit",
    )
    .await?;
    let action = "wf_instance.submit";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        None,
        service::submit(&mut tx, &wctx, &body).await
    );
    let id = id_of(&data, &["instance_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-007 审批决定
pub async fn decide(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<DecideReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_task", &principal, id);
    authorize_target(&state, &req_id, &principal, &target, "wf_task", "decide").await?;
    let action = "wf_task.decide";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_task",
        Some(id),
        service::decide(&mut tx, &wctx, id, &body, expected).await
    );
    let iid = id_of(&data, &["instance_id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_task", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    let _ = iid;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-008 转交或加签
pub async fn route_task(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<RouteReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_task", &principal, id);
    authorize_target(&state, &req_id, &principal, &target, "wf_task", "route").await?;
    let action = "wf_task.route";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_task",
        Some(id),
        service::route_task(&mut tx, &wctx, id, &body, expected).await
    );
    let tid = id_of(&data, &["task_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_task", tid),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-009 设定限时委托
pub async fn create_delegation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<DelegationReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = self_target("wf_delegation", &principal, Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_delegation",
        "create",
    )
    .await?;
    let action = "wf_delegation.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_delegation",
        None,
        service::create_delegation(&mut tx, &wctx, &body).await
    );
    let id = id_of(&data, &["delegation_id", "id"]);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_delegation", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-053 撤销限时委托（补口）
pub async fn revoke_delegation(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ReasonReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_delegation", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_delegation",
        "sm1008-1-a03",
    )
    .await?;
    let action = "wf_delegation.revoke";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_delegation",
        Some(id),
        service::revoke_delegation(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_delegation", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-010 申请人撤回
pub async fn withdraw(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ReasonReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_instance", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "withdraw",
    )
    .await?;
    let action = "wf_instance.withdraw";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        Some(id),
        service::withdraw(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-011 提交补正
pub async fn supplement(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<SupplementReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_instance", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "supplement",
    )
    .await?;
    let action = "wf_instance.supplement";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        Some(id),
        service::supplement(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-012 核实执行项
pub async fn verify_execution(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<VerifyReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_execution", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_execution",
        "verify",
    )
    .await?;
    let action = "wf_execution.verify";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_execution",
        Some(id),
        service::verify_execution(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_execution", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-013 重试审批执行
pub async fn retry_execution(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<RetryReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_execution", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_execution",
        "retry",
    )
    .await?;
    let action = "wf_execution.retry";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_execution",
        Some(id),
        service::retry_execution(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_execution", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-015/016 模板启停
pub async fn transition_template(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, act)): Path<(Uuid, String)>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let act = act.to_ascii_lowercase();
    if !matches!(act.as_str(), "sm1001-1-a01" | "sm1001-1-a02") {
        return Err(map_err(
            &req_id,
            ApiError::state_conflict("10_015_STATE", "当前状态无适用边"),
        ));
    }
    let target = self_target("wf_template", &principal, id);
    authorize_target(&state, &req_id, &principal, &target, "wf_template", &act).await?;
    let action = format!("wf_template.transition:{act}");
    let payload = json!({});
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_template",
        Some(id),
        service::template_action(&mut tx, &wctx, id, &act, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("wf_template", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-017/018/019 版本流转
pub async fn transition_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, act)): Path<(Uuid, String)>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let act = act.to_ascii_lowercase();
    if !matches!(
        act.as_str(),
        "sm1002-1-a02" | "sm1002-1-a03" | "sm1002-1-a04" | "sm1002-1-a05"
    ) {
        return Err(map_err(
            &req_id,
            ApiError::state_conflict("10_018_STATE", "当前状态无适用边"),
        ));
    }
    // API-10-018 固定权限点/尾码为 sm1002-1-a03；a04 为同源互斥别名，映射至同一权限点。
    let perm_act = if act == "sm1002-1-a04" {
        "sm1002-1-a03"
    } else {
        act.as_str()
    };
    let target = self_target("wf_version", &principal, id);
    authorize_target(&state, &req_id, &principal, &target, "wf_version", perm_act).await?;
    let action = format!("wf_version.transition:{perm_act}");
    let payload = json!({});
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_version",
        Some(id),
        service::version_action(&mut tx, &wctx, id, &act, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("wf_version", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// 解析 020 必填 Body：空体、非法 JSON 或缺 reason 均按 422 INVALID_FIELD 拒绝。
fn parse_reason_body(bytes: &[u8]) -> Result<ReasonReq, ApiError> {
    if bytes.is_empty() {
        return Err(ApiError::invalid_field("reason", "办理原因必填"));
    }
    let req: ReasonReq = serde_json::from_slice(bytes).map_err(|e| {
        ApiError::invalid_field("reason", format!("办理原因必填且请求体须合法: {e}"))
    })?;
    if req.reason.trim().is_empty() {
        return Err(ApiError::invalid_field("reason", "办理原因必填"));
    }
    Ok(req)
}

/// API-10-020 恢复挂起实例（reason 必填 ≤500，缺失/非法拒绝并落拒绝审计）
pub async fn resume_instance(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    raw_body: Bytes,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_instance", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "sm1006-1-a05",
    )
    .await?;
    let action = "wf_instance.sm1006-1-a05";
    let body: ReasonReq = match parse_reason_body(&raw_body) {
        Ok(b) => b,
        Err(e) => {
            record_rejection(
                &state,
                &req_id,
                &principal,
                action,
                "wf_instance",
                Some(id),
                &e,
            )
            .await;
            return Err(map_err(&req_id, e));
        }
    };
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        Some(id),
        service::resume_instance(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-021 终止实例
pub async fn terminate_instance(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ReasonReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_instance", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "sm1006-1-a11",
    )
    .await?;
    let action = "wf_instance.sm1006-1-a11";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        Some(id),
        service::terminate_instance(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-050 催办
pub async fn remind(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<RemindReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_instance", &principal, id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "remind",
    )
    .await?;
    let action = "wf_instance.remind";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_instance",
        Some(id),
        service::remind(&mut tx, &wctx, id, &body, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_instance", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-051 版本编辑器回显
pub async fn editor(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = self_target("wf_version", &principal, id);
    authorize_target(&state, &req_id, &principal, &target, "wf_version", "editor").await?;
    let data = query::editor_view(&state.pool, id)
        .await
        .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-014 查询本人待审批
pub async fn my_tasks(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default();
    let (items, has_more, next_cursor) =
        query::list_my_tasks(&state.pool, &principal, &params, state.now())
            .await
            .map_err(|e| map_err(&req_id, e))?;
    let page = hope_core::response::Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(Json(ok_page(&req_id, json!({"items": items}), page)).into_response())
}

/// API-10-052 查询本人申请
pub async fn my_applications(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default();
    let (items, has_more, next_cursor) =
        query::list_my_applications(&state.pool, &principal, &params, state.now())
            .await
            .map_err(|e| map_err(&req_id, e))?;
    let page = hope_core::response::Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(Json(ok_page(&req_id, json!({"items": items}), page)).into_response())
}

/// API-10-054 查询本人抄送箱
pub async fn my_cc(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    RawQuery(raw): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default();
    let (items, has_more, next_cursor) =
        query::list_my_cc(&state.pool, &principal, &params, state.now())
            .await
            .map_err(|e| map_err(&req_id, e))?;
    let page = hope_core::response::Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(Json(ok_page(&req_id, json!({"items": items}), page)).into_response())
}

/// API-10-055 抄送标记已读
pub async fn mark_cc_read(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let expected = require_if_match(&headers)?;
    let target = self_target("wf_cc", &principal, id);
    authorize_target(&state, &req_id, &principal, &target, "wf_cc", "read_mark").await?;
    let action = "wf_cc.read_mark";
    let payload = json!({});
    let mut tx = match start_write(&state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| map_err(&req_id, e))?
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
        "wf_cc",
        Some(id),
        service::mark_cc_read(&mut tx, &wctx, id, expected).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("wf_cc", id),
        Some(&data),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-10-056 按原单查询审批实例
pub async fn by_object(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path((resource, object_id)): Path<(String, Uuid)>,
    RawQuery(raw): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let target = self_target("wf_instance", &principal, object_id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "wf_instance",
        "list_by_object",
    )
    .await?;
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default();
    let limit: i64 = match params.get("limit") {
        Some(v) => v
            .parse()
            .map_err(|_| map_err(&req_id, ApiError::new(422, "10_056_FILTER", "limit 非法")))?,
        None => 20,
    };
    let (items, has_more, next_cursor) = service::list_by_object(
        &state.pool,
        &principal,
        &resource,
        object_id,
        params.get("cursor").map(String::as_str),
        limit,
        state.now(),
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    let page = hope_core::response::Page {
        has_more,
        next_cursor,
        total: None,
    };
    Ok(Json(ok_page(&req_id, json!({"items": items}), page)).into_response())
}

/// 供通用 records 路由回退时复用
pub async fn list_dispatch(
    state: &AppState,
    req_id: &str,
    principal: &Principal,
    resource: &str,
    raw_query: Option<&str>,
) -> Result<axum::response::Response, ApiErr> {
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw_query.unwrap_or("")).unwrap_or_default();
    let (items, has_more, next_cursor) =
        query::list_records(&state.pool, principal, resource, &params, state.now())
            .await
            .map_err(|e| map_err(req_id, e))?;
    let page = hope_core::response::Page {
        has_more,
        next_cursor,
        total: None,
    };
    let envelope = ok_page(req_id, json!({"items": items}), page);
    Ok(Json(envelope).into_response())
}

pub async fn get_dispatch(
    state: &AppState,
    req_id: &str,
    principal: &Principal,
    resource: &str,
    id: Uuid,
) -> ApiResult {
    let data = query::get_record(&state.pool, principal, resource, id, state.now())
        .await
        .map_err(|e| map_err(req_id, e))?;
    Ok(ApiOk::new(req_id, data))
}
