use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, TargetObject};
use hope_iam::models::{CreateSite, TransitionReq, UpdateSite, UpdateSiteBranding};
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write_snapshot, if_match,
    row_version_tx, start_write,
};
use crate::state::AppState;
use crate::svc_try;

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
        entity_id: principal.entity_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "cms_site", "create").await?;
    let action = "cms_site.create";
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
        "cms_site",
        None,
        hope_iam::create_site(&mut tx, &wctx, &body).await
    );
    let rv = row_version_tx(&mut tx, "cms_site", id).await;
    let response_data = json!({"site_id": id, "id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_site", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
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
    let action = "cms_site.update";
    authorize_existing(&state, &req_id, &principal, "cms_site", id, "update").await?;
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
        "cms_site",
        Some(id),
        hope_iam::update_site(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": version});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_site", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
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
    let action = "cms_site.branding";
    authorize_existing(&state, &req_id, &principal, "cms_site", id, "branding").await?;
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
        "cms_site",
        Some(id),
        hope_iam::update_site_branding(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": version});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_site", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

pub async fn transition_site(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<TransitionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_site", id, &act).await?;
    let action = format!("cms_site.transition:{act}");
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
    let (id, status, version, code, history_id) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        &action,
        "cms_site",
        Some(id),
        hope_iam::transition_site(&mut tx, &wctx, id, &act, if_match(&headers), &body.reason).await
    );
    let response_data = json!({
        "id": id,
        "status": status,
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
        ("cms_site", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}
