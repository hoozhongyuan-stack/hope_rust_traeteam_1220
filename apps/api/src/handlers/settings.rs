use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, TargetObject};
use hope_iam::models::TransitionReq;
use hope_settings::{
    CalendarException, CompanyProfile, CreateCalendar, CreateDictItem, CreateEntity,
    SettingPreview, SettingSubmit, SubmitMode, UpdateDictItem,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx, header_str};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write_snapshot, if_match,
    row_version_tx, start_write,
};
use crate::state::AppState;
use crate::svc_try;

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
        entity_id: principal.entity_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "sys_entity", "create").await?;
    let action = "sys_entity.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_entity",
        None,
        hope_settings::create_entity(&mut tx, &wctx, &body).await
    );
    let rv = row_version_tx(&mut tx, "sys_entity", id).await;
    let response_data = json!({"id": id, "active": false, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_entity", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

pub async fn transition_entity(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "sys_entity", id, &act).await?;
    let action = format!("sys_entity.transition:{act}");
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, active, version, code, history_id) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "sys_entity",
        Some(id),
        hope_settings::transition_entity(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            &body.reason
        )
        .await
    );
    let response_data = json!({
        "id": id,
        "active": active,
        "row_version": version,
        "action_code": code,
        "history_id": history_id
    });
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("sys_entity", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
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
    let action = "sys_setting.preview";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_setting",
        None,
        hope_settings::preview_setting(&mut tx, &wctx, &body).await
    );
    let id = data
        .get("preview_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| api_err(&req_id, ApiError::internal("preview id missing")))?;
    let rv = row_version_tx(&mut tx, "sys_setting", id).await;
    let mut data = data;
    if let Some(map) = data.as_object_mut() {
        map.insert("row_version".into(), json!(rv));
    }
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_setting", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-15-004 提交配置版本（预览绑定校验、重叠校验、重大变更复核）。
pub async fn submit_setting(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<SettingSubmit>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let action = "sys_setting.submit";
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "sys_setting",
        body.preview_id,
        "create",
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_setting",
        Some(body.preview_id),
        hope_settings::submit_setting(
            &mut tx,
            &wctx,
            SubmitMode::Direct,
            body.preview_id,
            None,
            "",
            None,
            body.approval_id
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_setting", body.preview_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-15-046/047 参数版本提交/取消（If-Match + reason + evidence_ids + approval_id）。
pub async fn transition_setting(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    if act != "sm1505-1-a01" && act != "sm1505-1-a02" {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("15_000_STATE", "未定义状态动作"),
        ));
    }
    authorize_existing(&state, &req_id, &principal, "sys_setting", id, &act).await?;
    let action = format!("sys_setting.transition:{act}");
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data: Value = if act == "sm1505-1-a01" {
        svc_try!(
            state,
            tx,
            req_id,
            principal,
            &action,
            "sys_setting",
            Some(id),
            hope_settings::submit_setting(
                &mut tx,
                &wctx,
                SubmitMode::Action,
                id,
                if_match(&headers),
                &body.reason,
                body.evidence_ids.as_deref(),
                body.approval_id
            )
            .await
        )
    } else {
        svc_try!(
            state,
            tx,
            req_id,
            principal,
            &action,
            "sys_setting",
            Some(id),
            hope_settings::cancel_setting(
                &mut tx,
                &wctx,
                id,
                if_match(&headers),
                &body.reason,
                body.evidence_ids.as_deref(),
                body.approval_id
            )
            .await
        )
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("sys_setting", id),
        Some(&data),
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
        entity_id: principal.entity_id,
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
    let action = "sys_dict_item.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_dict_item",
        None,
        hope_settings::create_dict_item(&mut tx, &wctx, &body).await
    );
    let response_data = json!({"id": id, "row_version": version});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_dict_item", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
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
    let action = "sys_dict_item.update";
    authorize_existing(&state, &req_id, &principal, "sys_dict_item", id, "update").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_dict_item",
        Some(id),
        hope_settings::update_dict_item(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": version});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_dict_item", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

pub async fn transition_dict_item(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "sys_dict_item", id, &act).await?;
    let action = format!("sys_dict_item.transition:{act}");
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
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, active, version, code, history_id) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "sys_dict_item",
        Some(id),
        hope_settings::transition_dict_item(
            &mut tx,
            &wctx,
            id,
            &act,
            if_match(&headers),
            &body.reason
        )
        .await
    );
    let response_data = json!({
        "id": id,
        "active": active,
        "row_version": version,
        "action_code": code,
        "history_id": history_id
    });
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("sys_dict_item", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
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
        entity_id: principal.entity_id,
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
    let action = "sys_calendar.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, revision) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_calendar",
        None,
        hope_settings::create_calendar(&mut tx, &wctx, &body).await
    );
    let rv = row_version_tx(&mut tx, "sys_calendar", id).await;
    let response_data = json!({"id": id, "revision": revision, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_calendar", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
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
    let action = "sys_calendar.exception";
    authorize_existing(&state, &req_id, &principal, "sys_calendar", id, "exception").await?;
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_calendar",
        Some(id),
        hope_settings::set_calendar_exception(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let day_id = data
        .get("id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(id);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_calendar_day", day_id),
        Some(&data),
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
    // 档案为部署级单例：授权目标按当前档案/操作者主体判定，请求主体有效性由服务层校验（15_128_ENTITY_INVALID）。
    let target = TargetObject {
        resource: "sys_profile",
        id: existing_id.unwrap_or(Uuid::nil()),
        entity_id: principal.entity_id,
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "sys_profile", "save").await?;
    let action = "sys_profile.save";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_settings::service::WriteCtx::new(&req_id, &principal, now, "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "sys_profile",
        existing_id,
        hope_settings::save_profile(&mut tx, &wctx, &body).await
    );
    let id = data
        .get("id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or_else(Uuid::nil);
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_profile", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
