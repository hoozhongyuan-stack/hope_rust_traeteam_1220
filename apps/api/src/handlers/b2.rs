use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::{ApiError, Principal, Realm, TargetObject};
use hope_crm::models::{
    AddContact, AdvanceStage, BatchAssign, CmsActionReq, ConvertLead, CreateCollaborator,
    CreateContentVersion, CreateCustomer, CreateDomain, CreateFollow, CreateFollowPlan, CreateForm,
    CreateLead, CreateOpportunity, CreatePage, CreatePool, CreateQuote, CreateRelease,
    CreateSiteCopy, FollowRevisionReq, PatchCustomer, PatchLead, PatchOpportunity, PlanActionReq,
    PoolActionReq, PoolClaim, ProtectionReq, PublicSubmit, ReasonOnly, RestoreRelease,
    SavePageVersion, TransferCustomer, UpdatePage,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, ApiQuery, Auth, RequestCtx, header_str};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write_snapshot, if_match, start_write,
};
use crate::state::AppState;
use crate::svc_try;

fn api_err(req_id: &str, e: ApiError) -> ApiErr {
    map_err(req_id, e)
}

fn create_target(principal: &Principal, resource: &'static str, id: Uuid) -> TargetObject {
    TargetObject {
        resource,
        id,
        owner_employee_id: principal.employee_id,
        dept_id: principal.primary_dept_id,
        site_id: principal.site_id,
        ..Default::default()
    }
}

fn site_target(site_id: Uuid, resource: &'static str) -> TargetObject {
    TargetObject {
        resource,
        id: site_id,
        site_id: Some(site_id),
        ..Default::default()
    }
}

fn no_target(resource: &'static str, id: Uuid) -> TargetObject {
    TargetObject {
        resource,
        id,
        ..Default::default()
    }
}

#[derive(Debug, Deserialize)]
pub struct RenderQuery {
    host: String,
    path: String,
    terminal: String,
}

/// API-01-001 解析官网页面（公开渲染服务，仅返回已发布快照）。
pub async fn render_page(
    State(state): State<AppState>,
    ctx: RequestCtx,
    ApiQuery(q): ApiQuery<RenderQuery>,
) -> ApiResult {
    let now = state.now();
    let data = hope_crm::cms::render_page(&state.pool, &q.host, &q.path, &q.terminal, now)
        .await
        .map_err(|e| api_err(&ctx.request_id, e))?;
    Ok(ApiOk::new(&ctx.request_id, data))
}

// ---------------- 站点复制、域名、页面与装修 ----------------

/// API-01-011 复制站点。
pub async fn copy_site(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateSiteCopy>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(id, "cms_site");
    authorize_target(&state, &req_id, &principal, &target, "cms_site", "create").await?;
    let action = "cms_site.copy";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let new_id = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "cms_site",
        Some(id),
        hope_crm::cms::copy_site(&mut tx, &wctx, id, &body).await
    );
    let response_data = json!({"site_id": new_id, "id": new_id, "status": "draft"});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_site", new_id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-01-012 申请域名绑定。
pub async fn create_domain(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateDomain>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_domain");
    authorize_target(&state, &req_id, &principal, &target, "cms_domain", "create").await?;
    let action = "cms_domain.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "cms_domain",
        Some(site_id),
        hope_crm::cms::create_domain(&mut tx, &wctx, site_id, &body).await
    );
    let response_data = json!({"id": id, "domain_id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_domain", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-01-030 新建页面。
pub async fn create_page(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreatePage>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(body.site_id, "cms_page");
    authorize_target(&state, &req_id, &principal, &target, "cms_page", "create").await?;
    let action = "cms_page.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "cms_page",
        None,
        hope_crm::cms::create_page(&mut tx, &wctx, &body).await
    );
    let response_data = json!({"id": id, "page_id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_page", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-01-035 修改页面基础资料。
pub async fn update_page(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<UpdatePage>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "cms_page", id, "update").await?;
    let action = "cms_page.update";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "cms_page",
        Some(id),
        hope_crm::cms::update_page(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_page", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-01-013 保存装修草稿。
pub async fn save_page_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<SavePageVersion>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_page_version");
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_page_version",
        "create",
    )
    .await?;
    let action = "cms_page_version.save";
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
        "cms_page_version",
        Some(site_id),
        hope_crm::cms::save_page_version(&mut tx, &wctx, site_id, if_match(&headers), &body).await
    );
    let version_id = data["version_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_page_version", version_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-016 编制内容版本。
pub async fn create_content_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateContentVersion>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = create_target(&principal, "cms_content_version", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_content_version",
        "create",
    )
    .await?;
    let action = "cms_content_version.create";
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
        "cms_content_version",
        None,
        hope_crm::cms::create_content_version(&mut tx, &wctx, &body).await
    );
    let version_id = data["version_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_content_version", version_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-022 创建发布批次。
pub async fn create_release(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateRelease>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_release");
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_release",
        "create",
    )
    .await?;
    let action = "cms_release.create";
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
        "cms_release",
        Some(site_id),
        hope_crm::cms::create_release(&mut tx, &wctx, site_id, if_match(&headers), &body).await
    );
    let release_id = data["release_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_release", release_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-023 恢复历史发布版本。
pub async fn restore_release(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(release_id): Path<Uuid>,
    ApiJson(body): ApiJson<RestoreRelease>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "cms_release",
        release_id,
        "restore",
    )
    .await?;
    let action = "cms_release.restore";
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
        "cms_release",
        Some(release_id),
        hope_crm::cms::restore_release(&mut tx, &wctx, release_id, &body).await
    );
    let new_id = data["release_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_release", new_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

struct VersionAction {
    resource: &'static str,
    id: Uuid,
    action_code: String,
    body: CmsActionReq,
}

/// 版本/内容状态机动作（cms-page-version / cms-content-version / cms-content）。
pub async fn transition_page_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let action = VersionAction {
        resource: "cms_page_version",
        id,
        action_code,
        body,
    };
    transition_version_inner(state, ctx, headers, principal, action).await
}

pub async fn transition_content_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let action = VersionAction {
        resource: "cms_content_version",
        id,
        action_code,
        body,
    };
    transition_version_inner(state, ctx, headers, principal, action).await
}

pub async fn transition_content(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let action = VersionAction {
        resource: "cms_content",
        id,
        action_code,
        body,
    };
    transition_version_inner(state, ctx, headers, principal, action).await
}

async fn transition_version_inner(
    state: AppState,
    ctx: RequestCtx,
    headers: HeaderMap,
    principal: Principal,
    action_req: VersionAction,
) -> ApiResult {
    let VersionAction {
        resource,
        id,
        action_code,
        body,
    } = action_req;
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, resource, id, &act).await?;
    let action = format!("{resource}.transition:{act}");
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
        resource,
        Some(id),
        hope_crm::cms::transition_version(
            &mut tx,
            &wctx,
            resource,
            id,
            &act,
            if_match(&headers),
            &body
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        (resource, id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------- 表单与公开咨询 ----------------

/// API-01-018 定义获客表单版本。
pub async fn create_form(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateForm>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_form");
    authorize_target(&state, &req_id, &principal, &target, "cms_form", "create").await?;
    let action = "cms_form.create";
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
        "cms_form",
        Some(site_id),
        hope_crm::cms::create_form(&mut tx, &wctx, site_id, if_match(&headers), &body).await
    );
    let form_id = data["form_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_form", form_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// 表单版本启用/停用（sm0116-1-a01/a03）。
pub async fn transition_form(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_form", id, &act).await?;
    let action = format!("cms_form.transition:{act}");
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
        "cms_form",
        Some(id),
        hope_crm::cms::transition_form(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_form", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-003 读取公开表单（Host 绑定站点域名；Origin/Referer 若带必须同源）。
pub async fn public_form(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let site_id = hope_crm::public::verify_public_request(
        &state.pool,
        header_str(&headers, "host"),
        header_str(&headers, "origin"),
        header_str(&headers, "referer"),
        false,
        false,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let data = hope_crm::cms::public_form(&state.pool, id, site_id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-004 提交咨询（公开访客，以表单编号作用域做幂等）。
pub async fn public_submit(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Path(form_id): Path<Uuid>,
    ApiJson(body): ApiJson<PublicSubmit>,
) -> ApiResult {
    let req_id = ctx.request_id;
    // B2 安全修复：写请求必须 Host/Origin/Referer 同源且站点 active+已发布，防跨站/维护期写入。
    let site_id = hope_crm::public::verify_public_request(
        &state.pool,
        header_str(&headers, "host"),
        header_str(&headers, "origin"),
        header_str(&headers, "referer"),
        true,
        true,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let public_principal = Principal {
        account_id: form_id,
        realm: Realm::Staff,
        employee_id: None,
        customer_id: None,
        member_id: None,
        session_id: Uuid::nil(),
        site_id: None,
        entity_id: None,
        display_name: "public".into(),
        primary_dept_id: None,
        subordinate_employee_ids: Vec::new(),
        allowed_site_ids: Vec::new(),
        allowed_customer_ids: Vec::new(),
    };
    let action = "cms.form.submit";
    let mut tx = match start_write(&state, &public_principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let key = header_str(&headers, "Idempotency-Key")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            api_err(
                &req_id,
                ApiError::bad_request("写操作必须携带 Idempotency-Key"),
            )
        })?
        .to_string();
    let wctx = hope_iam::WriteCtx::new(&req_id, &public_principal, state.now(), "api");
    let data = match hope_crm::cms::submit_form(
        &mut tx,
        &wctx,
        form_id,
        site_id,
        if_match(&headers),
        &key,
        &body,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    let submission_id = data["receipt"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &public_principal,
        action,
        &headers,
        ("cms_submission", submission_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-074/075 原始咨询重试/判无效。
pub async fn transition_submission(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_submission", id, &act).await?;
    let action = format!("cms_submission.transition:{act}");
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
        "cms_submission",
        Some(id),
        hope_crm::cms::transition_submission(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_submission", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------- CRM：线索、客户、跟进、商机、报价、公海 ----------------

/// API-02-002 新建线索。
pub async fn create_lead(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateLead>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = create_target(&principal, "crm_lead", Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "crm_lead", "create").await?;
    let action = "crm_lead.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, assignment, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "crm_lead",
        None,
        hope_crm::crm::create_lead(&mut tx, &wctx, &body).await
    );
    let response_data = json!({"lead_id": id, "assignment": assignment, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_lead", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-02-003 批量分配/转交线索。
pub async fn batch_assign_leads(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<BatchAssign>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = create_target(&principal, "crm_lead", Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "crm_lead", "assign").await?;
    let action = "crm_lead.assign_batch";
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
        "crm_lead",
        None,
        hope_crm::crm::batch_assign_leads(&mut tx, &wctx, &body).await
    );
    let first = body.items.first().map(|i| i.lead_id).unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_lead", first),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-030 修改线索基础资料。
pub async fn patch_lead(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchLead>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_lead", id, "update").await?;
    let action = "crm_lead.update";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "crm_lead",
        Some(id),
        hope_crm::crm::patch_lead(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_lead", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-02-006 转化线索。
pub async fn convert_lead(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ConvertLead>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_lead", id, "convert").await?;
    let action = "crm_lead.convert";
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
        "crm_lead",
        Some(id),
        hope_crm::crm::convert_lead(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_lead", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-038 线索入池（sm0201-2-a03）。
pub async fn lead_pool_action(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<PoolActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_lead", id, &act).await?;
    let action = format!("crm_lead.action:{act}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = if act == "sm0201-2-a03" {
        svc_try!(
            state,
            tx,
            req_id,
            principal,
            &action,
            "crm_lead",
            Some(id),
            hope_crm::crm::lead_to_pool(&mut tx, &wctx, id, if_match(&headers), &body).await
        )
    } else {
        let reason = ReasonOnly {
            reason: body.reason.clone(),
        };
        svc_try!(
            state,
            tx,
            req_id,
            principal,
            &action,
            "crm_lead",
            Some(id),
            hope_crm::crm::transition_lead(&mut tx, &wctx, id, if_match(&headers), &act, &reason)
                .await
        )
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_lead", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-007 登记企业客户。
pub async fn create_customer(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateCustomer>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = create_target(&principal, "crm_customer", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "crm_customer",
        "create",
    )
    .await?;
    let action = "crm_customer.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "crm_customer",
        None,
        hope_crm::crm::create_customer(&mut tx, &wctx, &body).await
    );
    let response_data = json!({"customer_id": id, "id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_customer", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-02-031 修改客户档案。
pub async fn patch_customer(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchCustomer>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_customer", id, "update").await?;
    let action = "crm_customer.update";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "crm_customer",
        Some(id),
        hope_crm::crm::patch_customer(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_customer", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-02-008 客户全景。
pub async fn customer_overview(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    authorize_existing(
        &state,
        &ctx.request_id,
        &principal,
        "crm_customer",
        id,
        "read",
    )
    .await?;
    let data = hope_crm::crm::customer_overview(&state.pool, id)
        .await
        .map_err(|e| api_err(&ctx.request_id, e))?;
    Ok(ApiOk::new(&ctx.request_id, data))
}

/// API-02-009 登记客户联系人。
pub async fn add_contact(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(customer_id): Path<Uuid>,
    ApiJson(body): ApiJson<AddContact>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer",
        customer_id,
        "update",
    )
    .await?;
    let action = "crm_customer.add_contact";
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
        "crm_customer",
        Some(customer_id),
        hope_crm::crm::add_contact(&mut tx, &wctx, customer_id, &body).await
    );
    let contact_id = data["contact_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_contact", contact_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-012 申请客户保护。
pub async fn create_protection(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(customer_id): Path<Uuid>,
    ApiJson(body): ApiJson<ProtectionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer",
        customer_id,
        "update",
    )
    .await?;
    let action = "crm_customer.protection";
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
        "crm_customer",
        Some(customer_id),
        hope_crm::crm::create_protection(&mut tx, &wctx, customer_id, &body).await
    );
    let pid = data["protection_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_protection", pid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-011 授予客户协作。
pub async fn create_collaborator(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(customer_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateCollaborator>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer",
        customer_id,
        "collaborator",
    )
    .await?;
    let action = "crm_customer.collaborator";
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
        "crm_customer",
        Some(customer_id),
        hope_crm::crm::create_collaborator(&mut tx, &wctx, customer_id, &body).await
    );
    let cid = data["collaborator_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_collaborator", cid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-023 转交客户。
pub async fn transfer_customer(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(customer_id): Path<Uuid>,
    ApiJson(body): ApiJson<TransferCustomer>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer",
        customer_id,
        "transfer",
    )
    .await?;
    // B2-QA-01：强制转移默认不对任何内置角色开放，须显式授予 crm_sensitive/customer_transfer。
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "crm_sensitive",
        "customer_transfer",
    )
    .await?;
    let action = "crm_customer.transfer";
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
        "crm_customer",
        Some(customer_id),
        hope_crm::crm::transfer_customer(&mut tx, &wctx, customer_id, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_customer", customer_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

async fn authorize_follow_target(
    state: &AppState,
    req_id: &str,
    principal: &Principal,
    body: &CreateFollow,
) -> ApiResult<()> {
    if let Some(lead) = body.lead_id {
        authorize_existing(state, req_id, principal, "crm_lead", lead, "follow").await?;
    }
    if let Some(customer) = body.customer_id {
        authorize_existing(state, req_id, principal, "crm_customer", customer, "follow").await?;
    }
    Ok(())
}

/// API-02-013 登记实际跟进。
pub async fn create_follow(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateFollow>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_follow_target(&state, &req_id, &principal, &body).await?;
    let action = "crm_follow.create";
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
        "crm_follow",
        body.lead_id.or(body.customer_id),
        hope_crm::crm::create_follow(&mut tx, &wctx, &body).await
    );
    let fid = data["follow_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_follow", fid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-022 更正跟进记录。
pub async fn revise_follow(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(follow_id): Path<Uuid>,
    ApiJson(body): ApiJson<FollowRevisionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_follow",
        follow_id,
        "update",
    )
    .await?;
    let action = "crm_follow.revision";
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
        "crm_follow",
        Some(follow_id),
        hope_crm::crm::revise_follow(&mut tx, &wctx, follow_id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_follow", follow_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-014 创建跟进计划。
pub async fn create_follow_plan(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateFollowPlan>,
) -> ApiResult {
    let req_id = ctx.request_id;
    if let Some(lead) = body.lead_id {
        authorize_existing(&state, &req_id, &principal, "crm_lead", lead, "follow").await?;
    }
    if let Some(customer) = body.customer_id {
        authorize_existing(
            &state,
            &req_id,
            &principal,
            "crm_customer",
            customer,
            "follow",
        )
        .await?;
    }
    let action = "crm_follow_plan.create";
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
        "crm_follow_plan",
        body.lead_id.or(body.customer_id),
        hope_crm::crm::create_follow_plan(&mut tx, &wctx, &body).await
    );
    let pid = data["plan_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_follow_plan", pid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-063/064 跟进计划完成/取消。
pub async fn transition_follow_plan(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<PlanActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_follow_plan", id, &act).await?;
    let action = format!("crm_follow_plan.transition:{act}");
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
        "crm_follow_plan",
        Some(id),
        hope_crm::crm::transition_follow_plan(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_follow_plan", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-015 新建商机。
pub async fn create_opportunity(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateOpportunity>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer",
        body.customer_id,
        "update",
    )
    .await?;
    let action = "crm_opportunity.create";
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
        "crm_opportunity",
        Some(body.customer_id),
        hope_crm::crm::create_opportunity(&mut tx, &wctx, &body).await
    );
    let oid = data["opportunity_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_opportunity", oid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-033 修改商机基础资料。
pub async fn patch_opportunity(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchOpportunity>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_opportunity", id, "update").await?;
    let action = "crm_opportunity.update";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "crm_opportunity",
        Some(id),
        hope_crm::crm::patch_opportunity(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let response_data = json!({"id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_opportunity", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-02-016 推进销售阶段。
pub async fn advance_stage(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<AdvanceStage>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_opportunity", id, "stage").await?;
    let action = "crm_opportunity.stage";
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
        "crm_opportunity",
        Some(id),
        hope_crm::crm::advance_stage(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_opportunity", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-067/068/069 商机暂停/激活/输单。
pub async fn transition_opportunity(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ReasonOnly>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_opportunity", id, &act).await?;
    let action = format!("crm_opportunity.transition:{act}");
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
        "crm_opportunity",
        Some(id),
        hope_crm::crm::transition_opportunity(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_opportunity", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-018 编制报价版本。
pub async fn create_quote(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(opportunity_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateQuote>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_opportunity",
        opportunity_id,
        "quote",
    )
    .await?;
    let action = "crm_quote.create";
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
        "crm_opportunity",
        Some(opportunity_id),
        hope_crm::crm::create_quote(&mut tx, &wctx, opportunity_id, if_match(&headers), &body)
            .await
    );
    let qid = data["quote_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_quote", qid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-075/076/077 报价提交/出具/作废。
pub async fn transition_quote(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_quote", id, &act).await?;
    let action = format!("crm_quote.transition:{act}");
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
        "crm_quote",
        Some(id),
        hope_crm::crm::transition_quote(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_quote", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-026 新建公海池。
pub async fn create_pool(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreatePool>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = no_target("crm_pool", Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "crm_pool", "create").await?;
    let action = "crm_pool.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let (id, rv) = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "crm_pool",
        None,
        hope_crm::crm::create_pool(&mut tx, &wctx, &body).await
    );
    let response_data = json!({"id": id, "pool_id": id, "row_version": rv});
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_pool", id),
        Some(&response_data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, response_data))
}

/// API-02-005 领取公海记录。
pub async fn claim_pool(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(pool_id): Path<Uuid>,
    ApiJson(body): ApiJson<PoolClaim>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = no_target("crm_pool", pool_id);
    authorize_target(&state, &req_id, &principal, &target, "crm_pool", "claim").await?;
    let action = "crm_pool.claim";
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
        "crm_pool",
        Some(pool_id),
        hope_crm::crm::claim_pool(&mut tx, &wctx, pool_id, &body).await
    );
    let object_type = if body.kind == "lead" {
        "crm_lead"
    } else {
        "crm_customer"
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        (object_type, body.object_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// 公海池停用/启用。
pub async fn transition_pool(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ReasonOnly>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_pool", id, &act).await?;
    let action = format!("crm_pool.transition:{act}");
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
        "crm_pool",
        Some(id),
        hope_crm::crm::transition_pool(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_pool", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

#[derive(Debug, Deserialize)]
pub struct TodoQuery {
    status: Option<String>,
    limit: Option<i64>,
}

/// API-13-003 查询个人待办。
pub async fn list_todos(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    ApiQuery(q): ApiQuery<TodoQuery>,
) -> ApiResult {
    let target = no_target("desk_todo", Uuid::nil());
    authorize_target(
        &state,
        &ctx.request_id,
        &principal,
        &target,
        "desk_todo",
        "list",
    )
    .await?;
    let items = hope_crm::crm::list_todos(
        &state.pool,
        &principal,
        q.status.as_deref(),
        q.limit.unwrap_or(50),
    )
    .await
    .map_err(|e| api_err(&ctx.request_id, e))?;
    Ok(ApiOk::new(&ctx.request_id, json!({"items": items})))
}

/// API-13-004 打开待办目标。
pub async fn todo_target(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    authorize_existing(&state, &ctx.request_id, &principal, "desk_todo", id, "read").await?;
    let data = hope_crm::crm::todo_target(&state.pool, &principal, id)
        .await
        .map_err(|e| api_err(&ctx.request_id, e))?;
    Ok(ApiOk::new(&ctx.request_id, data))
}

// ---------------------------------------------------------------------------
// P0 补充：受控上传/下载/导出、报价投递与接收人确认、最小复核接口
// ---------------------------------------------------------------------------

fn file_target(principal: &Principal, id: Uuid) -> TargetObject {
    TargetObject {
        resource: "sys_file",
        id,
        owner_account_id: Some(principal.account_id),
        ..Default::default()
    }
}

fn upload_target(principal: &Principal, id: Uuid) -> TargetObject {
    TargetObject {
        resource: "sys_upload",
        id,
        owner_account_id: Some(principal.account_id),
        ..Default::default()
    }
}

/// API-15-007 申请员工上传会话。
pub async fn upload_init(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<hope_crm::models::UploadInit>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = upload_target(&principal, Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "sys_upload", "create").await?;
    let action = "sys_upload.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match hope_crm::files::upload_init(&mut tx, &wctx, &body).await {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    let upload_id = data["id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_upload", upload_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-15-008 提交上传核验。
pub async fn upload_complete(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(upload_id): Path<Uuid>,
    ApiJson(body): ApiJson<hope_crm::models::UploadComplete>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "sys_upload",
        upload_id,
        "update",
    )
    .await?;
    let action = "sys_upload.complete";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match hope_crm::files::upload_complete(&mut tx, &wctx, upload_id, &body).await {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    let file_id = data["file_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_file", file_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-15-009 员工读取受控文件内容（逐次重验权限与文件状态并写审计）。
pub async fn download_file(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(file_id): Path<Uuid>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let now = state.now();
    // TBD-90 A / B4-A-18：被 fin_* 凭据引用的私密文件先过跨模块归属守卫；
    // 未被财务引用的文件保持原 sys_file:content 规则判定。
    let fin_guard = hope_finance::files::guard_fin_file_download(
        &state.pool,
        &req_id,
        &principal,
        file_id,
        now,
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    if !fin_guard {
        authorize_existing(&state, &req_id, &principal, "sys_file", file_id, "content").await?;
    }
    let (bytes, media_type, name) =
        hope_crm::files::download_file(&state.pool, &req_id, &principal, file_id, now)
            .await
            .map_err(|e| api_err(&req_id, e))?;
    let safe_name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok(axum::response::Response::builder()
        .status(axum::http::StatusCode::OK)
        .header("content-type", media_type)
        .header("content-length", bytes.len().to_string())
        .header(
            "content-disposition",
            format!("attachment; filename=\"{safe_name}\""),
        )
        .header("cache-control", "no-store")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| axum::response::Response::new(axum::body::Body::empty())))
}

/// API-15-013 申请导出数据（A 版最小受控导出，按字段权限与数据范围生成）。
pub async fn export_records(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<hope_crm::models::ExportReq>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let target = file_target(&principal, Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "sys_file", "create").await?;
    let action = "sys_file.export";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v).into_response()),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match hope_crm::files::export_records(&state.pool, &mut tx, &wctx, &body).await {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    let file_id = data["file_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("sys_file", file_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let envelope = hope_core::response::accepted(&req_id, data);
    Ok((axum::http::StatusCode::ACCEPTED, axum::Json(envelope)).into_response())
}

/// API-02-019 发送报价（服务端生成 delivery_id 并确定接收人成员，P0-2）。
pub async fn send_quote_delivery(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(quote_id): Path<Uuid>,
    ApiJson(body): ApiJson<hope_crm::models::QuoteDeliveryReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_quote",
        quote_id,
        "deliver",
    )
    .await?;
    let action = "crm_quote.delivery";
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
        "crm_quote",
        Some(quote_id),
        hope_crm::crm::send_quote_delivery(&mut tx, &wctx, quote_id, if_match(&headers), &body)
            .await
    );
    let delivery_id = data["delivery_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_quote_delivery", delivery_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-020 客户查看收到的报价。
pub async fn portal_quote_view(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(quote_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "crm_quote",
        id: quote_id,
        customer_id: principal.customer_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "crm_quote", "read").await?;
    let data = hope_crm::crm::portal_quote_view(&state.pool, &principal, quote_id, state.now())
        .await
        .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-021 客户确认报价（仅接收人；delivery_id 由服务端核对/缺省自动匹配）。
pub async fn portal_quote_confirm(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(quote_id): Path<Uuid>,
    ApiJson(body): ApiJson<hope_crm::models::QuoteConfirmReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = TargetObject {
        resource: "crm_quote",
        id: quote_id,
        customer_id: principal.customer_id,
        ..Default::default()
    };
    authorize_target(&state, &req_id, &principal, &target, "crm_quote", "confirm").await?;
    let action = "crm_quote.confirm";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match hope_crm::crm::confirm_quote(&mut tx, &wctx, quote_id, &body).await {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_quote", quote_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------- P0-4 最小复核接口 ----------------

fn review_target(principal: &Principal, id: Uuid) -> TargetObject {
    TargetObject {
        resource: "crm_review",
        id,
        owner_employee_id: principal.employee_id,
        dept_id: principal.primary_dept_id,
        ..Default::default()
    }
}

async fn submit_review(
    state: &AppState,
    ctx: RequestCtx,
    headers: HeaderMap,
    principal: Principal,
    action: &str,
    input: hope_crm::crm::ReviewInput,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = review_target(&principal, Uuid::nil());
    authorize_target(state, &req_id, &principal, &target, "crm_review", "create").await?;
    let payload = json!({
        "kind": input.kind,
        "customer_id": input.customer_id,
        "lead_id": input.lead_id,
        "reason": input.reason,
        "evidence": input.evidence
    });
    let mut tx = match start_write(state, &principal, action, &headers, &payload)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match hope_crm::crm::create_review(&mut tx, &wctx, &input).await {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    let review_id = data["review_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil());
    finish_write_snapshot(
        state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_review", review_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// 协作申请（A 版最小接口，进入 crm_review 待复核）。
pub async fn create_collaboration_request(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<hope_crm::models::ReviewCreateReq>,
) -> ApiResult {
    let input = hope_crm::crm::ReviewInput {
        kind: "collaboration",
        customer_id: body.customer_id,
        lead_id: body.lead_id,
        target_customer_id: body.target_customer_id,
        target_lead_id: body.target_lead_id,
        evidence: json!({
            "employee_id": body.proposed_employee_id,
            "role": body.role,
            "grants": body.grants
        }),
        reason: body.reason,
    };
    submit_review(
        &state,
        ctx,
        headers,
        principal,
        "crm_review.create:collaboration",
        input,
    )
    .await
}

/// 归属申诉（A 版最小接口）。
pub async fn create_ownership_appeal(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<hope_crm::models::ReviewCreateReq>,
) -> ApiResult {
    let input = hope_crm::crm::ReviewInput {
        kind: "ownership",
        customer_id: body.customer_id,
        lead_id: body.lead_id,
        target_customer_id: body.target_customer_id,
        target_lead_id: body.target_lead_id,
        evidence: json!({
            "proposed_employee_id": body.proposed_employee_id,
            "object_id": body.object_id
        }),
        reason: body.reason,
    };
    submit_review(
        &state,
        ctx,
        headers,
        principal,
        "crm_review.create:ownership",
        input,
    )
    .await
}

/// 客户删除申请（通过后进入回收站，不物理删除）。
pub async fn create_customer_delete_request(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(customer_id): Path<Uuid>,
    ApiJson(body): ApiJson<ReasonOnly>,
) -> ApiResult {
    let req_id = ctx.request_id.clone();
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer",
        customer_id,
        "update",
    )
    .await?;
    let input = hope_crm::crm::ReviewInput {
        kind: "delete",
        customer_id: Some(customer_id),
        lead_id: None,
        target_customer_id: None,
        target_lead_id: None,
        evidence: json!({}),
        reason: body.reason,
    };
    submit_review(
        &state,
        ctx,
        headers,
        principal,
        "crm_review.create:delete",
        input,
    )
    .await
}

/// 线索合并（保留原咨询与来源，合并后退出分配）。
pub async fn merge_lead(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(source_id): Path<Uuid>,
    ApiJson(body): ApiJson<hope_crm::models::LeadMergeReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_lead", source_id, "update").await?;
    let action = "crm_lead.merge";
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
        "crm_lead",
        Some(source_id),
        hope_crm::crm::merge_lead(
            &mut tx,
            &wctx,
            source_id,
            body.target_lead_id,
            if_match(&headers),
            &body.reason
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_lead", source_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-060/061/062 复核裁定/拒绝/撤回。
pub async fn transition_review(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<hope_crm::models::ReviewActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_review", id, &act).await?;
    let action = format!("crm_review.transition:{act}");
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
        "crm_review",
        Some(id),
        hope_crm::crm::transition_review(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_review", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-053 / SM0209-1 咨询交接结果人工核实（确认新建/确认追加/判无效，P0-4 A）。
pub async fn transition_inquiry(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<hope_crm::models::InquiryActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_inquiry", id, &act).await?;
    let action = format!("crm_inquiry.transition:{act}");
    let mut tx = match start_write(&state, &principal, &action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => return Ok(ApiOk::new(&req_id, v)),
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = match hope_crm::crm::transition_inquiry(
        &mut tx,
        &wctx,
        id,
        &act,
        if_match(&headers),
        &body,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.rollback().await;
            return Err(api_err(&req_id, e));
        }
    };
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_inquiry", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
