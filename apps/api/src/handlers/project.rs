//! 模块 04 项目交付（B3 S2）：API-04-001 ~ API-04-094。
//! 全部写操作：Idempotency-Key 首响应快照、If-Match 版本、逐对象鉴权、同事务审计脱敏；
//! 客户门户按身份域、成员与站点准入、pm_member 披露 scope 复核。

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{ApiError, Page, Principal, Realm, TargetObject};
use hope_delivery::models::{
    ActionReq, ChangeDecision, CreateAcceptance, CreateChange, CreateDefect, CreateDelivery,
    CreateDeployment, CreateHandover, CreateMember, CreateMilestone, CreateProject,
    CreateRequirement, CreateRisk, CreateTask, CreateTemplate, CreateWorklog, DecideAcceptance,
    PatchProject, PatchTask, UpdateMember,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, ApiQuery, Auth, RequestCtx};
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

// ---------------------------------------------------------------------------
// 业务操作（API-04-001 ~ 011、015）与建档配置/资料维护（019~021）
// ---------------------------------------------------------------------------

/// API-04-001 按合同立项。
pub async fn create_project(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateProject>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let contract: Option<(Option<Uuid>, Uuid, Uuid)> =
        sqlx::query_as("SELECT entity_id, customer_id, owner_id FROM ct_contract WHERE id = $1")
            .bind(body.contract_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let Some((entity_id, customer_id, owner_id)) = contract else {
        return Err(api_err(&req_id, ApiError::not_found()));
    };
    let target = TargetObject {
        resource: "pm_project",
        id: Uuid::nil(),
        owner_employee_id: Some(body.manager_id),
        entity_id,
        customer_id: Some(customer_id),
        site_id: principal.site_id,
        collaborator_employee_ids: vec![owner_id],
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "pm_project", "create").await?;
    let action = "pm_project.create";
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
        "pm_project",
        None,
        hope_delivery::service::create_project(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "project_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_project", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

macro_rules! project_child_create {
    ($name:ident, $act:literal, $svc:path, $body:ty, $id_key:literal, $otype:literal) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path(project_id): Path<Uuid>,
            ApiJson(body): ApiJson<$body>,
        ) -> ApiResult {
            let req_id = ctx.request_id;
            authorize_existing(&state, &req_id, &principal, "pm_project", project_id, $act).await?;
            let action = format!("pm_project.{}", $act);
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
                "pm_project",
                Some(project_id),
                $svc(&mut tx, &wctx, project_id, if_match(&headers), &body).await
            );
            let id = id_from(&data, $id_key);
            finish_write_snapshot(
                &state,
                tx,
                &principal,
                &action,
                &headers,
                ($otype, id),
                Some(&data),
            )
            .await
            .map_err(|e| api_err(&req_id, e))?;
            Ok(ApiOk::new(&req_id, data))
        }
    };
}

project_child_create!(
    create_milestone,
    "milestone",
    hope_delivery::service::create_milestone,
    CreateMilestone,
    "milestone_id",
    "pm_milestone"
);
project_child_create!(
    create_requirement,
    "requirement",
    hope_delivery::service::create_requirement,
    CreateRequirement,
    "requirement_id",
    "pm_requirement"
);
project_child_create!(
    create_task,
    "task",
    hope_delivery::service::create_task,
    CreateTask,
    "task_id",
    "pm_task"
);
project_child_create!(
    create_risk,
    "risk",
    hope_delivery::service::create_risk,
    CreateRisk,
    "risk_id",
    "pm_risk"
);
project_child_create!(
    create_change,
    "change",
    hope_delivery::service::create_change,
    CreateChange,
    "change_id",
    "pm_change"
);
project_child_create!(
    create_defect,
    "defect",
    hope_delivery::service::create_defect,
    CreateDefect,
    "defect_id",
    "pm_defect"
);
project_child_create!(
    create_deployment,
    "deployment",
    hope_delivery::service::create_deployment,
    CreateDeployment,
    "deployment_id",
    "pm_deployment"
);
project_child_create!(
    create_delivery,
    "delivery",
    hope_delivery::service::create_delivery,
    CreateDelivery,
    "delivery_id",
    "pm_delivery"
);
project_child_create!(
    create_acceptance,
    "acceptance",
    hope_delivery::service::create_acceptance,
    CreateAcceptance,
    "acceptance_id",
    "pm_acceptance"
);
project_child_create!(
    create_handover,
    "handover",
    hope_delivery::service::create_handover,
    CreateHandover,
    "handover_id",
    "pm_handover"
);

/// API-04-005 登记工时。
pub async fn create_worklog(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(task_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateWorklog>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "pm_task", task_id, "worklog").await?;
    let action = "pm_task.worklog";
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
        "pm_task",
        Some(task_id),
        hope_delivery::service::create_worklog(&mut tx, &wctx, task_id, if_match(&headers), &body)
            .await
    );
    let id = id_from(&data, "worklog_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_worklog", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-019 新建项目模板。
pub async fn create_template(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateTemplate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "pm_template",
        id: Uuid::nil(),
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_template",
        "create",
    )
    .await?;
    let action = "pm_template.create";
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
        "pm_template",
        None,
        hope_delivery::service::create_template(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_template", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-020 修改交付项目基础资料。
pub async fn patch_project(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchProject>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "pm_project", id, "update").await?;
    let action = "pm_project.update";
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
        "pm_project",
        Some(id),
        hope_delivery::service::patch_project(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_project", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-021 修改项目任务基础资料。
pub async fn patch_task(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchTask>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "pm_task", id, "update").await?;
    let action = "pm_task.update";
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
        "pm_task",
        Some(id),
        hope_delivery::service::patch_task(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_task", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 人工流转（API-04-022 ~ 058）
// ---------------------------------------------------------------------------

macro_rules! transition_handler {
    ($name:ident, $path_res:literal, $table:literal, $svc:path) => {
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
            authorize_existing(&state, &req_id, &principal, $path_res, id, &act).await?;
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

transition_handler!(
    transition_project,
    "pm_project",
    "pm_project",
    hope_delivery::service::transition_project
);
transition_handler!(
    transition_template,
    "pm_template",
    "pm_template",
    hope_delivery::service::transition_template
);
transition_handler!(
    transition_milestone,
    "pm_milestone",
    "pm_milestone",
    hope_delivery::service::transition_milestone
);
transition_handler!(
    transition_requirement,
    "pm_requirement",
    "pm_requirement",
    hope_delivery::service::transition_requirement
);
transition_handler!(
    transition_task,
    "pm_task",
    "pm_task",
    hope_delivery::service::transition_task
);
transition_handler!(
    transition_change,
    "pm_change",
    "pm_change",
    hope_delivery::service::transition_change
);
transition_handler!(
    transition_defect,
    "pm_defect",
    "pm_defect",
    hope_delivery::service::transition_defect
);
transition_handler!(
    transition_deployment,
    "pm_deployment",
    "pm_deployment",
    hope_delivery::service::transition_deployment
);
transition_handler!(
    transition_acceptance,
    "pm_acceptance",
    "pm_acceptance",
    hope_delivery::service::transition_acceptance
);
transition_handler!(
    transition_risk,
    "pm_risk",
    "pm_risk",
    hope_delivery::service::transition_risk
);

/// S2 最小补丁：新增项目成员/客户披露成员。
pub async fn create_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(project_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateMember>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "pm_project",
        project_id,
        "member",
    )
    .await?;
    let action = "pm_project.member";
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
        "pm_project",
        Some(project_id),
        hope_delivery::service::create_member(
            &mut tx,
            &wctx,
            project_id,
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
        action,
        &headers,
        ("pm_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// S2 最小补丁：修改项目成员角色/客户披露 scope/有效期。
pub async fn update_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((project_id, id)): Path<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<UpdateMember>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "pm_project",
        project_id,
        "member",
    )
    .await?;
    let action = "pm_project.member.update";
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
        "pm_project",
        Some(project_id),
        hope_delivery::service::update_member(
            &mut tx,
            &wctx,
            project_id,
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
        ("pm_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// S2 最小补丁：移除项目成员/撤回客户披露。
pub async fn remove_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((project_id, id)): Path<(Uuid, Uuid)>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "pm_project",
        project_id,
        "member",
    )
    .await?;
    let action = "pm_project.member.remove";
    let payload = json!({"project_id": project_id, "id": id});
    let mut tx = match start_write(&state, &principal, action, &headers, &payload)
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
        "pm_project",
        Some(project_id),
        hope_delivery::service::remove_member(&mut tx, &wctx, project_id, id, if_match(&headers))
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 客户门户（API-04-012 ~ 014、016 ~ 018）
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct PortalProjectQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

fn require_customer_realm(principal: &Principal, req_id: &str) -> ApiResult<()> {
    if principal.realm != Realm::Customer || principal.customer_id.is_none() {
        return Err(api_err(
            req_id,
            ApiError::new(403, "04_012_PROJECT_ACCESS", "仅客户成员可访问"),
        ));
    }
    Ok(())
}

fn portal_target(principal: &Principal, resource: &'static str, id: Uuid) -> TargetObject {
    TargetObject {
        resource,
        id,
        customer_id: principal.customer_id,
        site_id: principal.site_id,
        ..Default::default()
    }
}

/// API-04-012 查询对客项目。
pub async fn portal_projects(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    ApiQuery(q): ApiQuery<PortalProjectQuery>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, "pm_project", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_project",
        "portal_list",
    )
    .await?;
    let (items, page) = hope_delivery::portal::portal_list(
        &state.pool,
        &principal,
        q.cursor.as_deref(),
        q.limit,
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let envelope = ok_page(&req_id, json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}

/// API-04-013 查阅项目进展。
pub async fn portal_project(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(project_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, "pm_project", project_id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_project",
        "portal_read",
    )
    .await?;
    let data =
        hope_delivery::portal::portal_project(&state.pool, &principal, project_id, state.now())
            .await
            .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-017 读取待验收版本。
pub async fn portal_acceptance_view(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, "pm_acceptance", id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_acceptance",
        "portal_read",
    )
    .await?;
    let data =
        hope_delivery::portal::portal_acceptance_view(&state.pool, &principal, id, state.now())
            .await
            .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-014 提交客户验收意见。
pub async fn portal_acceptance_decide(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<DecideAcceptance>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, "pm_acceptance", id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_acceptance",
        "portal_decide",
    )
    .await?;
    let action = "pm_acceptance.portal_decide";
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
        "pm_acceptance",
        Some(id),
        hope_delivery::portal::portal_decide(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_acceptance", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-018 读取客户变更版本。
pub async fn portal_change_view(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, "pm_change", id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_change",
        "portal_read",
    )
    .await?;
    let data = hope_delivery::portal::portal_change_view(&state.pool, &principal, id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-04-016 客户确认项目变更。
pub async fn portal_change_decide(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ChangeDecision>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, "pm_change", id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "pm_change",
        "portal_decide",
    )
    .await?;
    let action = "pm_change.portal_decide";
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
        "pm_change",
        Some(id),
        hope_delivery::portal::portal_change_decide(&mut tx, &wctx, id, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("pm_change", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// 供通用记录路由调用的项目交付列表查询参数（白名单在 query.rs 内校验）。
pub async fn pm_list(
    state: &AppState,
    principal: &Principal,
    resource: &str,
    query: HashMap<String, String>,
) -> Result<(Vec<Value>, Page), ApiError> {
    hope_delivery::query::list_records(&state.pool, principal, resource, &query, state.now()).await
}
