use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, TargetObject};
use hope_iam::models::TransitionReq;
use hope_settings::{
    CalendarException, CompanyProfile, CreateCalendar, CreateDictItem, CreateEntity,
    SettingPreview, SettingSubmit, UpdateDictItem,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx, header_str};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write, if_match, start_write,
};
use crate::state::AppState;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

pub async fn health(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
) -> ApiResult {
    let req_id = ctx.request_id;
    if let Some(expected) = &state.config.probe_token {
        let provided = header_str(&headers, "X-Probe-Token").unwrap_or("");
        if provided != expected {
            return Err(api_err(&req_id, ApiError::forbidden("探针凭据无效")));
        }
    }
    Ok(ApiOk::new(
        &req_id,
        json!({
            "healthy": true,
            "time": hope_core::format_beijing(state.now()),
            "version": env!("CARGO_PKG_VERSION")
        }),
    ))
}

pub async fn readiness(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
) -> ApiResult {
    let req_id = ctx.request_id;
    if let Some(expected) = &state.config.probe_token {
        let provided = header_str(&headers, "X-Probe-Token").unwrap_or("");
        if provided != expected {
            return Err(api_err(&req_id, ApiError::forbidden("探针凭据无效")));
        }
    }
    let ready = hope_db::ping(&state.pool).await;
    if ready {
        Ok(ApiOk::new(&req_id, json!({"ready": true})))
    } else {
        Err(api_err(&req_id, ApiError::unavailable("数据库不可用")))
    }
}

pub async fn create_entity(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateEntity>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "sys_entity",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "sys_entity", "create").await?;
    let mut tx = match start_write(&state, &principal, "sys_entity.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_settings::create_entity(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_entity.create",
        &headers,
        "sys_entity",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"id": id, "active": true})))
}

pub async fn transition_entity(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "sys_entity", id, &act).await?;
    let mut tx = match start_write(&state, &principal, "sys_entity.transition", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, active, version, code, history_id) = hope_settings::transition_entity(
        &mut tx,
        &wctx,
        id,
        &act,
        if_match(&headers),
        &body.reason,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_entity.transition",
        &headers,
        "sys_entity",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "id": id,
            "active": active,
            "row_version": version,
            "action_code": code,
            "history_id": history_id
        }),
    ))
}

async fn setting_target(state: &AppState, scope_key: &str) -> TargetObject {
    let now = state.now();
    if let Ok(uuid) = Uuid::parse_str(scope_key) {
        for resource in ["cms_site", "sys_entity", "org_dept"] {
            if let Ok(t) = hope_iam::load_target(&state.pool, resource, uuid, now).await {
                return TargetObject {
                    resource: "sys_setting",
                    id: Uuid::nil(),
                    dept_id: t.dept_id,
                    dept_ancestors: t.dept_ancestors,
                    entity_id: t.entity_id,
                    site_id: t.site_id,
                    ..Default::default()
                };
            }
        }
    }
    TargetObject {
        resource: "sys_setting",
        id: Uuid::nil(),
        site_id: None,
        ..Default::default()
    }
}

pub async fn preview_setting(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<SettingPreview>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = setting_target(&state, &body.scope_key).await;
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "sys_setting",
        "preview",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "sys_setting.preview", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_settings::preview_setting(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let id = data
        .get("preview_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| api_err(&req_id, ApiError::internal("preview id missing")))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_setting.preview",
        &headers,
        "sys_setting",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn submit_setting(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<SettingSubmit>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "sys_setting",
        body.preview_id,
        "create",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "sys_setting.submit", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_settings::submit_setting(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_setting.submit",
        &headers,
        "sys_setting",
        body.preview_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn transition_setting(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "sys_setting", id, &act).await?;
    let payload = json!({"id": id, "action": act, "reason": body.reason});
    let mut tx = match start_write(
        &state,
        &principal,
        "sys_setting.transition",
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data: Value = if act.ends_with("a01") {
        hope_settings::submit_setting(
            &mut tx,
            &wctx,
            &SettingSubmit {
                preview_id: id,
                approval_id: None,
            },
        )
        .await
        .map_err(|e| api_err(&req_id, e))?
    } else if act.ends_with("a02") {
        hope_settings::cancel_setting(&mut tx, &wctx, id, if_match(&headers), &body.reason)
            .await
            .map_err(|e| api_err(&req_id, e))?
    } else {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("15_000_STATE", "未定义状态动作"),
        ));
    };
    finish_write(
        &state,
        tx,
        &principal,
        "sys_setting.transition",
        &headers,
        "sys_setting",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn create_dict_item(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateDictItem>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "sys_dict_item",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "sys_dict_item",
        "create",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "sys_dict_item.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = hope_settings::create_dict_item(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_dict_item.create",
        &headers,
        "sys_dict_item",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
}

pub async fn update_dict_item(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdateDictItem>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "sys_dict_item", id, "update").await?;
    let mut tx = match start_write(&state, &principal, "sys_dict_item.update", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) =
        hope_settings::update_dict_item(&mut tx, &wctx, id, if_match(&headers), &body)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_dict_item.update",
        &headers,
        "sys_dict_item",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
}

pub async fn transition_dict_item(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "sys_dict_item", id, &act).await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "sys_dict_item.transition",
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, active, version, code, history_id) = hope_settings::transition_dict_item(
        &mut tx,
        &wctx,
        id,
        &act,
        if_match(&headers),
        &body.reason,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_dict_item.transition",
        &headers,
        "sys_dict_item",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "id": id,
            "active": active,
            "row_version": version,
            "action_code": code,
            "history_id": history_id
        }),
    ))
}

pub async fn create_calendar(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateCalendar>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "sys_calendar",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "sys_calendar",
        "create",
    )
    .await?;
    let mut tx = match start_write(&state, &principal, "sys_calendar.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, revision) = hope_settings::create_calendar(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "sys_calendar.create",
        &headers,
        "sys_calendar",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"id": id, "revision": revision})))
}

pub async fn calendar_exception(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<CalendarException>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "sys_calendar", id, "exception").await?;
    let mut tx = match start_write(
        &state,
        &principal,
        "sys_calendar.exception",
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_settings::set_calendar_exception(&mut tx, &wctx, id, if_match(&headers), &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let day_id = data
        .get("id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(id);
    finish_write(
        &state,
        tx,
        &principal,
        "sys_calendar.exception",
        &headers,
        "sys_calendar_day",
        day_id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

pub async fn company_profile(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CompanyProfile>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let existing_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM sys_profile ORDER BY created_at ASC LIMIT 1")
            .fetch_optional(&state.pool)
            .await
            .map_err(|e| api_err(&req_id, ApiError::internal(e)))?;
    let target = TargetObject {
        resource: "sys_profile",
        id: existing_id.unwrap_or(Uuid::nil()),
        entity_id: Some(body.default_entity_id),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "sys_profile", "save").await?;
    let mut tx = match start_write(&state, &principal, "sys_profile.save", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = hope_settings::save_profile(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    let id = data
        .get("id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::nil);
    finish_write(
        &state,
        tx,
        &principal,
        "sys_profile.save",
        &headers,
        "sys_profile",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
