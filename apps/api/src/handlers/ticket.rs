//! B3 S3 模块 05 工单管理 Handler（API-05-001 ~ 079）。
//! 写操作统一走 Idempotency-Key 首响应快照、If-Match 版本、逐对象鉴权与同事务审计脱敏。

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{ApiError, Principal, Realm, TargetObject};
use hope_ticket::models::{
    AssignReq, CallbackReq, ChargeConfirmReq, ChargeReq, CreateCategory, CreateGroup,
    CreateIncident, CreatePortalTicket, CreateShift, CreateStaffTicket, FeedbackReq, PatchGroup,
    PortalMessageReq, PriorityReq, RatingReq, RemoteGrantReq, ReopenReq, ScopeReq, SolutionReq,
    StaffMessageReq, WorklogReq,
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

fn require_customer(principal: &Principal, req_id: &str, code: &str) -> Result<(), ApiErr> {
    if principal.realm != Realm::Customer {
        return Err(api_err(
            req_id,
            ApiError::new(403, code, "仅客户成员可访问"),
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

// ---------------------------------------------------------------------------
// 门户（客户）
// ---------------------------------------------------------------------------

/// API-05-001 客户提交工单。
pub async fn portal_create_ticket(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreatePortalTicket>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer(&principal, &req_id, "05_001_CATEGORY_OFF")?;
    let target = portal_target(&principal, "svc_ticket", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "svc_ticket",
        "portal_create",
    )
    .await?;
    let action = "svc_ticket.portal_create";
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
        "svc_ticket",
        None,
        hope_ticket::service::create_portal_ticket(&mut tx, &wctx, body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("svc_ticket", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-05-003 客户工单列表。
pub async fn portal_tickets(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    require_customer(&principal, &req_id, "05_003_TICKET_SCOPE")?;
    let target = portal_target(&principal, "svc_ticket", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "svc_ticket",
        "portal_list",
    )
    .await?;
    let params: HashMap<String, String> =
        serde_urlencoded::from_str(raw.as_deref().unwrap_or("")).unwrap_or_default();
    let (items, page) =
        hope_ticket::portal::list_tickets(&state.pool, &principal, &params, state.now())
            .await
            .map_err(|e| api_err(&req_id, e))?;
    let envelope = ok_page(&req_id, json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}

/// API-05-004 客户查阅工单进度。
pub async fn portal_ticket_view(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer(&principal, &req_id, "05_004_TICKET_HIDDEN")?;
    let target = portal_target(&principal, "svc_ticket", id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "svc_ticket",
        "portal_read",
    )
    .await?;
    let data = hope_ticket::portal::view_ticket(&state.pool, &principal, id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

macro_rules! portal_child_write {
    ($name:ident, $res:literal, $act:literal, $act_name:literal, $body:ty, $svc:path) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path(id): Path<Uuid>,
            ApiJson(body): ApiJson<$body>,
        ) -> ApiResult {
            let req_id = ctx.request_id;
            require_customer(&principal, &req_id, $act_name)?;
            let target = portal_target(&principal, $res, Uuid::nil());
            authorize_target(&state, &req_id, &principal, &target, $res, $act).await?;
            let action = $act_name;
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
                "svc_ticket",
                Some(id),
                $svc(&mut tx, &wctx, id, if_match(&headers), body).await
            );
            finish_write_snapshot(
                &state,
                tx,
                &principal,
                action,
                &headers,
                ("svc_ticket", id),
                Some(&data),
            )
            .await
            .map_err(|e| api_err(&req_id, e))?;
            Ok(ApiOk::new(&req_id, data))
        }
    };
}

fn same_id(id: Uuid, _data: &Value) -> Uuid {
    id
}

/// 工单子对象写操作：逐对象鉴权按子资源权限点，目标范围继承工单主体/客户/站点。
macro_rules! ticket_child_write {
    ($name:ident, $auth_res:literal, $auth_act:literal, $act_name:literal, $body:ty, $svc:path, $otype:literal) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path(id): Path<Uuid>,
            ApiJson(body): ApiJson<$body>,
        ) -> ApiResult {
            let req_id = ctx.request_id;
            let mut target = hope_iam::load_target(&state.pool, "svc_ticket", id, state.now())
                .await
                .map_err(|e| api_err(&req_id, e))?;
            target.id = Uuid::nil();
            target.resource = $auth_res;
            authorize_target(&state, &req_id, &principal, &target, $auth_res, $auth_act).await?;
            let action = $act_name;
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
                "svc_ticket",
                Some(id),
                $svc(&mut tx, &wctx, id, if_match(&headers), body).await
            );
            finish_write_snapshot(
                &state,
                tx,
                &principal,
                action,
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

// API-05-005 客户补充留言。
portal_child_write!(
    portal_ticket_message,
    "svc_ticket",
    "portal_message",
    "svc_ticket.portal_message",
    PortalMessageReq,
    hope_ticket::service::portal_message
);

// API-05-011 客户确认远程协助范围。
portal_child_write!(
    portal_remote_grant,
    "svc_remote",
    "portal_create",
    "svc_remote.portal_create",
    RemoteGrantReq,
    hope_ticket::ops::portal_remote
);

// API-05-012 客户确认额外服务费。
portal_child_write!(
    portal_charge_confirm,
    "svc_charge",
    "portal_confirm",
    "svc_charge.portal_confirm",
    ChargeConfirmReq,
    hope_ticket::ops::portal_charge_confirm
);

// API-05-014 客户反馈解决结果。
portal_child_write!(
    portal_feedback,
    "svc_solution",
    "portal_feedback",
    "svc_solution.portal_feedback",
    FeedbackReq,
    hope_ticket::ops::portal_feedback
);

// API-05-015 客户申请重开。
portal_child_write!(
    portal_reopen,
    "svc_ticket",
    "portal_reopen",
    "svc_ticket.portal_reopen",
    ReopenReq,
    hope_ticket::ops::portal_reopen
);

// API-05-016 客户提交评价。
portal_child_write!(
    portal_rating,
    "svc_rating",
    "create",
    "svc_rating.create",
    RatingReq,
    hope_ticket::ops::portal_rating
);

/// API-05-006 员工工单二级动作统一宏（先逐对象鉴权、再幂等首响应快照、If-Match、同事务审计）。
macro_rules! ticket_write {
    ($name:ident, $auth_res:literal, $auth_act:literal, $act_name:literal, $body:ty, $svc:path, $otype:literal, $oid:expr) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path(id): Path<Uuid>,
            ApiJson(body): ApiJson<$body>,
        ) -> ApiResult {
            let req_id = ctx.request_id;
            authorize_existing(&state, &req_id, &principal, $auth_res, id, $auth_act).await?;
            let action = $act_name;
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
                $otype,
                Some(id),
                $svc(&mut tx, &wctx, id, if_match(&headers), body).await
            );
            let oid = $oid(id, &data);
            finish_write_snapshot(
                &state,
                tx,
                &principal,
                action,
                &headers,
                ($otype, oid),
                Some(&data),
            )
            .await
            .map_err(|e| api_err(&req_id, e))?;
            Ok(ApiOk::new(&req_id, data))
        }
    };
}

// ---------------------------------------------------------------------------
// 员工：工单受理与处理
// ---------------------------------------------------------------------------

/// API-05-002 客服代录工单。
pub async fn staff_create_ticket(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateStaffTicket>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "svc_ticket",
        id: Uuid::nil(),
        customer_id: Some(body.customer_id),
        site_id: principal.site_id,
        owner_employee_id: principal.employee_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "svc_ticket", "create").await?;
    let action = "svc_ticket.create";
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
        "svc_ticket",
        None,
        hope_ticket::service::create_staff_ticket(&mut tx, &wctx, body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("svc_ticket", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// API-05-006 核实工单权益。
ticket_write!(
    staff_scope,
    "svc_ticket",
    "scope",
    "svc_ticket.scope",
    ScopeReq,
    hope_ticket::service::verify_scope,
    "svc_ticket",
    same_id
);

// staff_assign
ticket_child_write!(
    staff_assign,
    "svc_assignment",
    "assign",
    "svc_assignment.assign",
    AssignReq,
    hope_ticket::service::assign,
    "svc_ticket"
);

// staff_message
ticket_child_write!(
    staff_message,
    "svc_message",
    "create",
    "svc_message.create",
    StaffMessageReq,
    hope_ticket::service::staff_message,
    "svc_ticket"
);

// API-05-009 调整优先级。
ticket_write!(
    staff_priority,
    "svc_ticket",
    "priority",
    "svc_ticket.priority",
    PriorityReq,
    hope_ticket::service::change_priority,
    "svc_ticket",
    same_id
);

// staff_worklog
ticket_child_write!(
    staff_worklog,
    "svc_worklog",
    "create",
    "svc_worklog.create",
    WorklogReq,
    hope_ticket::ops::create_worklog,
    "svc_ticket"
);

// staff_solution
ticket_child_write!(
    staff_solution,
    "svc_solution",
    "create",
    "svc_solution.create",
    SolutionReq,
    hope_ticket::ops::submit_solution,
    "svc_ticket"
);

// staff_charge_create
ticket_child_write!(
    staff_charge_create,
    "svc_charge",
    "create",
    "svc_charge.create",
    ChargeReq,
    hope_ticket::ops::create_charge,
    "svc_ticket"
);

// ---------------------------------------------------------------------------
// 员工：定义资料（018～022）
// ---------------------------------------------------------------------------

macro_rules! def_create {
    ($name:ident, $auth_res:literal, $act:literal, $action:literal, $body:ty, $svc:path, $otype:literal) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            ApiJson(body): ApiJson<$body>,
        ) -> ApiResult {
            let req_id = ctx.request_id;
            let target = TargetObject {
                resource: $auth_res,
                id: Uuid::nil(),
                site_id: principal.site_id,
                owner_employee_id: principal.employee_id,
                shared: true,
                ..Default::default()
            };
            authorize_target(&state, &req_id, &principal, &target, $auth_res, $act).await?;
            let action = $action;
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
                $otype,
                None,
                $svc(&mut tx, &wctx, body).await
            );
            let id = id_from(&data, "id");
            finish_write_snapshot(
                &state,
                tx,
                &principal,
                action,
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

def_create!(
    create_svc_group,
    "svc_group",
    "create",
    "svc_group.create",
    CreateGroup,
    hope_ticket::defs::create_group,
    "svc_group"
);
def_create!(
    create_svc_category,
    "svc_category",
    "create",
    "svc_category.create",
    CreateCategory,
    hope_ticket::defs::create_category,
    "svc_category"
);
def_create!(
    create_svc_shift,
    "svc_shift",
    "create",
    "svc_shift.create",
    CreateShift,
    hope_ticket::defs::create_shift,
    "svc_shift"
);
def_create!(
    create_svc_incident,
    "svc_incident",
    "create",
    "svc_incident.create",
    CreateIncident,
    hope_ticket::defs::create_incident,
    "svc_incident"
);

/// API-05-022 维护服务组。
pub async fn patch_svc_group(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchGroup>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "svc_group", id, "update").await?;
    let action = "svc_group.update";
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
        "svc_group",
        Some(id),
        hope_ticket::defs::patch_group(&mut tx, &wctx, id, if_match(&headers), body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("svc_group", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 员工：状态机动作（023～040）与回访（079）
// ---------------------------------------------------------------------------

macro_rules! transition_handler {
    ($name:ident, $path_res:literal, $table:literal, $svc:path) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            headers: HeaderMap,
            Auth(principal): Auth,
            Path((id, action_code)): Path<(Uuid, String)>,
            ApiJson(body): ApiJson<hope_ticket::models::ActionReq>,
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
                $svc(&mut tx, &wctx, id, &act, if_match(&headers), body).await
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
    transition_svc_group,
    "svc_group",
    "svc_group",
    hope_ticket::defs::transition_group
);
transition_handler!(
    transition_svc_category,
    "svc_category",
    "svc_category",
    hope_ticket::defs::transition_category
);
transition_handler!(
    transition_svc_incident,
    "svc_incident",
    "svc_incident",
    hope_ticket::defs::transition_incident
);
transition_handler!(
    transition_svc_ticket,
    "svc_ticket",
    "svc_ticket",
    hope_ticket::defs::transition_ticket
);
transition_handler!(
    transition_svc_assignment,
    "svc_assignment",
    "svc_assignment",
    hope_ticket::defs::transition_assignment
);
transition_handler!(
    transition_svc_charge,
    "svc_charge",
    "svc_charge",
    hope_ticket::defs::transition_charge
);

/// API-05-079 工单回访登记。
pub async fn rating_callback(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<CallbackReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "svc_rating", id, "callback").await?;
    let action = "svc_rating.callback";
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
        "svc_rating",
        Some(id),
        hope_ticket::defs::rating_callback(&mut tx, &wctx, id, if_match(&headers), body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("svc_rating", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
