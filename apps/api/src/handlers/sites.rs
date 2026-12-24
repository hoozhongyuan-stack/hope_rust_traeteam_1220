use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, TargetObject};
use hope_iam::models::{CreateSite, TransitionReq, UpdateSite, UpdateSiteBranding};
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write, if_match, start_write,
};
use crate::state::AppState;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

pub async fn create_site(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateSite>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "cms_site",
        id: Uuid::nil(),
        site_id: principal.site_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "cms_site", "create").await?;
    let mut tx = match start_write(&state, &principal, "cms_site.create", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let id = hope_iam::create_site(&mut tx, &wctx, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "cms_site.create",
        &headers,
        "cms_site",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"site_id": id, "id": id})))
}

pub async fn update_site(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdateSite>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "cms_site", id, "update").await?;
    let mut tx = match start_write(&state, &principal, "cms_site.update", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) = hope_iam::update_site(&mut tx, &wctx, id, if_match(&headers), &body)
        .await
        .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "cms_site.update",
        &headers,
        "cms_site",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
}

pub async fn branding(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdateSiteBranding>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "cms_site", id, "branding").await?;
    let mut tx = match start_write(&state, &principal, "cms_site.branding", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, version) =
        hope_iam::update_site_branding(&mut tx, &wctx, id, if_match(&headers), &body)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "cms_site.branding",
        &headers,
        "cms_site",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({"id": id, "row_version": version}),
    ))
}

fn family_for(action: &str) -> Option<&'static str> {
    if action.ends_with("a01") || action.ends_with("a02") || action.ends_with("a03") {
        Some("enable")
    } else if action.ends_with("a04") {
        Some("maintenance")
    } else if action.ends_with("a05") || action.ends_with("a06") {
        Some("disable")
    } else if action.ends_with("a07") || action.ends_with("a08") {
        Some("recycle")
    } else if action.ends_with("a09") {
        Some("restore")
    } else {
        None
    }
}

pub async fn transition_site(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_site", id, &act).await?;
    let Some(family) = family_for(&act) else {
        return Err(api_err(
            &req_id,
            ApiError::state_conflict("01_000_STATE", "未定义状态动作"),
        ));
    };
    let mut tx = match start_write(&state, &principal, "cms_site.transition", &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let now = state.now();
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, now, "api");
    let (id, status, version, code, history_id) =
        hope_iam::transition_site(&mut tx, &wctx, id, family, if_match(&headers), &body.reason)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    finish_write(
        &state,
        tx,
        &principal,
        "cms_site.transition",
        &headers,
        "cms_site",
        id,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(
        &req_id,
        json!({
            "id": id,
            "status": status,
            "row_version": version,
            "action_code": code,
            "history_id": history_id
        }),
    ))
}
