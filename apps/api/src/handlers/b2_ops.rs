//! P2 页面必需写接口处理器：沿用统一 start_write / finish_write_snapshot 幂等与审计模式，
//! 首响应 data 写入幂等快照，重放与首响应同形。

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{Page, Principal, TargetObject};
use hope_crm::models::{
    ChatActionReq, ChatReplyReq, CmsActionReq, ContactEmploymentReq, CreateCampaign,
    CreateCampaignCost, CreateDemo, CreateDirectory, CreateMedia, CreatePipeline,
    CreateRouteMember, CreateRoutingRule, CreateSeoRule, CreateStage, CustomerActionReq,
    CustomerMergeReq, DemoActionReq, DemoRescheduleReq, PatchContact, PatchDirectory, PatchDomain,
    PortalMemberPatch, ReasonOnly, SeoScanReq,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiJson, ApiQuery, Auth, RequestCtx};
use crate::handlers::{
    WriteStart, authorize_existing, authorize_target, finish_write_snapshot, if_match, start_write,
};
use crate::state::AppState;
use crate::svc_try;

fn api_err(req_id: &str, e: hope_core::ApiError) -> ApiErr {
    map_err(req_id, e)
}

fn site_target(site_id: Uuid, resource: &'static str) -> TargetObject {
    TargetObject {
        resource,
        id: site_id,
        site_id: Some(site_id),
        ..Default::default()
    }
}

fn create_target(principal: &Principal, resource: &'static str) -> TargetObject {
    TargetObject {
        resource,
        id: Uuid::nil(),
        owner_employee_id: principal.employee_id,
        dept_id: principal.primary_dept_id,
        site_id: principal.site_id,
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

fn id_from(data: &serde_json::Value, key: &str) -> Uuid {
    data.get(key)
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .unwrap_or(Uuid::nil())
}

/// 客户中心成员管理入口：先校验身份域（API-01-132/133/134 的 01_xxx_MEMBER_SCOPE 错误码），
/// 再做 RBAC 权限点（portal.member_list/update/disable）校验；逐对象管理员校验在服务层完成。
async fn authorize_portal_member(
    state: &AppState,
    req_id: &str,
    principal: &Principal,
    action: &str,
    scope_code: &'static str,
) -> Result<(), ApiErr> {
    let Some(customer_id) = principal.customer_id else {
        return Err(api_err(
            req_id,
            hope_core::ApiError::new(403, scope_code, "企业授权无效"),
        ));
    };
    if principal.realm != hope_core::Realm::Customer {
        return Err(api_err(
            req_id,
            hope_core::ApiError::new(403, scope_code, "企业授权无效"),
        ));
    }
    let target = TargetObject {
        resource: "portal",
        id: customer_id,
        customer_id: Some(customer_id),
        ..Default::default()
    };
    authorize_target(state, req_id, principal, &target, "portal", action).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 域名 / 栏目 / 页面 / 素材
// ---------------------------------------------------------------------------

/// PATCH /staff/records/cms-domain/{id}：改主域（需 verified）/跳转主域/证书引用。
pub async fn patch_domain(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchDomain>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "cms_domain", id, "update").await?;
    let action = "cms_domain.update";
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
        "cms_domain",
        Some(id),
        hope_crm::ops::patch_domain(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_domain", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// POST /staff/actions/cms-domain/{id}/{action}：复验(a04)/解绑(a05~a07)/设主域(a08)。
pub async fn transition_domain(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_domain", id, &act).await?;
    let action = format!("cms_domain.transition:{act}");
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
        "cms_domain",
        Some(id),
        hope_crm::ops::transition_domain(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_domain", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-015 新增栏目。
pub async fn create_directory(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateDirectory>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_directory");
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_directory",
        "create",
    )
    .await?;
    let action = "cms_directory.create";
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
        "cms_directory",
        Some(site_id),
        hope_crm::ops::create_directory(&mut tx, &wctx, site_id, &body).await
    );
    let id = id_from(&data, "directory_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_directory", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// PATCH /staff/records/cms-directory/{id}：栏目改名/排序/上级/终端/目标页。
pub async fn patch_directory(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchDirectory>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "cms_directory", id, "update").await?;
    let action = "cms_directory.update";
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
        "cms_directory",
        Some(id),
        hope_crm::ops::patch_directory(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_directory", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-056/057 栏目停用/启用。
pub async fn transition_directory(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_directory", id, &act).await?;
    let action = format!("cms_directory.transition:{act}");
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
        "cms_directory",
        Some(id),
        hope_crm::ops::transition_directory(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_directory", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-043/044/045/046 页面手工上线/下架/回收/恢复（SM0103-1）。
pub async fn transition_page(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_page", id, &act).await?;
    let action = format!("cms_page.transition:{act}");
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
        "cms_page",
        Some(id),
        hope_crm::ops::transition_page(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_page", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-017 登记可复用素材（cms_media）。
pub async fn create_media(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateMedia>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = create_target(&principal, "cms_media");
    authorize_target(&state, &req_id, &principal, &target, "cms_media", "create").await?;
    let action = "cms_media.create";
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
        "cms_media",
        None,
        hope_crm::ops::create_media(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "media_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_media", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 活动 / 费用 / SEO
// ---------------------------------------------------------------------------

/// API-01-019 配置推广活动。
pub async fn create_campaign(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateCampaign>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_campaign");
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_campaign",
        "create",
    )
    .await?;
    let action = "cms_campaign.create";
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
        "cms_campaign",
        Some(site_id),
        hope_crm::ops::create_campaign(&mut tx, &wctx, site_id, &body).await
    );
    let id = id_from(&data, "campaign_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_campaign", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-020 登记渠道费用。
pub async fn create_campaign_cost(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(campaign_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateCampaignCost>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "cms_campaign",
        campaign_id,
        "update",
    )
    .await?;
    let action = "cms_campaign_cost.create";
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
        "cms_campaign_cost",
        Some(campaign_id),
        hope_crm::ops::create_campaign_cost(&mut tx, &wctx, campaign_id, &body).await
    );
    let id = id_from(&data, "cost_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_campaign_cost", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-033 新建搜索及跳转配置。
pub async fn create_seo_rule(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateSeoRule>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = site_target(body.site_id, "cms_seo_rule");
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_seo_rule",
        "create",
    )
    .await?;
    let action = "cms_seo_rule.create";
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
        "cms_seo_rule",
        Some(body.site_id),
        hope_crm::ops::create_seo_rule(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_seo_rule", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-076/077 搜索及跳转配置启用/停用。
pub async fn transition_seo_rule(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_seo_rule", id, &act).await?;
    let action = format!("cms_seo_rule.transition:{act}");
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
        "cms_seo_rule",
        Some(id),
        hope_crm::ops::transition_seo_rule(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_seo_rule", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-078/079 搜索检查问题忽略/重开。
pub async fn transition_seo_issue(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_seo_issue", id, &act).await?;
    let action = format!("cms_seo_issue.transition:{act}");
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
        "cms_seo_issue",
        Some(id),
        hope_crm::ops::transition_seo_issue(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_seo_issue", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-021 执行 SEO 巡检（202 受理）。
pub async fn create_seo_scan(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(site_id): Path<Uuid>,
    ApiJson(body): ApiJson<SeoScanReq>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let target = site_target(site_id, "cms_seo_issue");
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "cms_seo_issue",
        "create",
    )
    .await?;
    let action = "cms_seo_scan.create";
    let mut tx = match start_write(&state, &principal, action, &headers, &body)
        .await
        .map_err(|e| api_err(&req_id, e))?
    {
        WriteStart::Replay(v) => {
            let envelope = hope_core::response::accepted(&req_id, v);
            return Ok((axum::http::StatusCode::ACCEPTED, axum::Json(envelope)).into_response());
        }
        WriteStart::Tx(tx) => tx,
    };
    let wctx = hope_iam::WriteCtx::new(&req_id, &principal, state.now(), "api");
    let data = svc_try!(
        state,
        tx,
        req_id,
        principal,
        action,
        "cms_seo_issue",
        Some(site_id),
        hope_crm::ops::create_seo_scan(&mut tx, &wctx, site_id, &body).await
    );
    let id = id_from(&data, "job_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("cms_seo_scan", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let envelope = hope_core::response::accepted(&req_id, data);
    Ok((axum::http::StatusCode::ACCEPTED, axum::Json(envelope)).into_response())
}

/// GET /staff/jobs/{job_id}/progress：巡检任务进度（按站点逐对象鉴权）。
pub async fn seo_scan_progress(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(job_id): Path<Uuid>,
) -> ApiResult {
    let (site_id, data) = hope_crm::ops::seo_scan_progress(&state.pool, job_id)
        .await
        .map_err(|e| api_err(&ctx.request_id, e))?;
    let target = site_target(site_id, "cms_site");
    authorize_target(
        &state,
        &ctx.request_id,
        &principal,
        &target,
        "cms_site",
        "read",
    )
    .await?;
    Ok(ApiOk::new(&ctx.request_id, data))
}

/// API-01-072/073 营销弹窗启用/停用。
pub async fn transition_prompt(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_prompt", id, &act).await?;
    let action = format!("cms_prompt.transition:{act}");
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
        "cms_prompt",
        Some(id),
        hope_crm::ops::transition_prompt(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_prompt", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 客服坐席台
// ---------------------------------------------------------------------------

/// API-01-080/081/082 会话转接/接入/结束（SM0123-1）。
pub async fn transition_chat(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ChatActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "cms_chat", id, &act).await?;
    let action = format!("cms_chat.transition:{act}");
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
        "cms_chat",
        Some(id),
        hope_crm::ops::transition_chat(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_chat", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-131 发送人工客服回复。
pub async fn chat_reply(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(chat_id): Path<Uuid>,
    ApiJson(body): ApiJson<ChatReplyReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "cms_chat", chat_id, "reply").await?;
    let action = format!("cms_chat.reply:{chat_id}");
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
        "cms_chat",
        Some(chat_id),
        hope_crm::ops::chat_reply(&mut tx, &wctx, chat_id, if_match(&headers), &body).await
    );
    let line_id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("cms_chat_line", line_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

#[derive(Debug, Deserialize)]
pub struct TranscriptQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

/// API-01-140 读取坐席会话正文。
pub async fn chat_transcript(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(chat_id): Path<Uuid>,
    ApiQuery(q): ApiQuery<TranscriptQuery>,
) -> Result<axum::response::Response, ApiErr> {
    let data = hope_crm::ops::chat_transcript(
        &state.pool,
        &principal,
        chat_id,
        q.cursor.as_deref(),
        q.limit,
        state.now(),
    )
    .await
    .map_err(|e| api_err(&ctx.request_id, e))?;
    let page = Page {
        has_more: data["page"]["has_more"].as_bool().unwrap_or(false),
        next_cursor: data["page"]["next_cursor"].as_str().map(str::to_string),
        total: None,
    };
    let envelope = ok_page(&ctx.request_id, json!({"items": data["items"]}), page);
    Ok(axum::Json(envelope).into_response())
}

// ---------------------------------------------------------------------------
// CRM：客户五维流转 / 合并 / 联系渠道 / 离职 / 协作撤销
// ---------------------------------------------------------------------------

/// API-02-039~050 客户五维流转（SM0202-1/2/3/4）。
pub async fn transition_customer(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CustomerActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_customer", id, &act).await?;
    let action = format!("crm_customer.transition:{act}");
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
        "crm_customer",
        Some(id),
        hope_crm::ops::transition_customer(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_customer", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-010 申请合并客户。
pub async fn create_customer_merge_request(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(customer_id): Path<Uuid>,
    ApiJson(body): ApiJson<CustomerMergeReq>,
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
    let action = "crm_review.create:merge";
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
        hope_crm::ops::create_customer_merge_request(&mut tx, &wctx, customer_id, &body).await
    );
    let id = id_from(&data, "review_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_review", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-032 修改联系人基础资料与联系方式。
pub async fn patch_contact(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchContact>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_contact", id, "update").await?;
    let action = "crm_contact.update";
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
        "crm_contact",
        Some(id),
        hope_crm::ops::patch_contact(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_contact", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// SM0205-1 企业联系人关系核实/离职。
pub async fn transition_customer_contact(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<ContactEmploymentReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_customer_contact",
        id,
        &act,
    )
    .await?;
    let action = format!("crm_customer_contact.employment:{act}");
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
        "crm_customer_contact",
        Some(id),
        hope_crm::ops::transition_customer_contact(
            &mut tx,
            &wctx,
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
        ("crm_customer_contact", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// SM0217-1 业务协作撤销。
pub async fn transition_collaborator(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_collaborator", id, &act).await?;
    let action = format!("crm_collaborator.transition:{act}");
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
        "crm_collaborator",
        Some(id),
        hope_crm::ops::transition_collaborator(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_collaborator", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 分配规则 / 分配成员 / 销售流程与阶段 / 产品演示
// ---------------------------------------------------------------------------

/// API-02-004 配置自动分配规则。
pub async fn create_routing_rule(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateRoutingRule>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = no_target("crm_route_rule", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "crm_route_rule",
        "create",
    )
    .await?;
    let action = "crm_route_rule.create";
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
        "crm_route_rule",
        None,
        hope_crm::ops::create_routing_rule(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "rule_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_route_rule", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-027 新建分配成员。
pub async fn create_route_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateRouteMember>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = no_target("crm_route_member", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "crm_route_member",
        "create",
    )
    .await?;
    let action = "crm_route_member.create";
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
        "crm_route_member",
        None,
        hope_crm::ops::create_route_member(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_route_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-028 新建销售流程。
pub async fn create_pipeline(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreatePipeline>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = no_target("crm_pipeline", Uuid::nil());
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "crm_pipeline",
        "create",
    )
    .await?;
    let action = "crm_pipeline.create";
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
        "crm_pipeline",
        None,
        hope_crm::ops::create_pipeline(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_pipeline", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-029 新建销售阶段。
pub async fn create_stage(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateStage>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = no_target("crm_stage", Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "crm_stage", "create").await?;
    let action = "crm_stage.create";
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
        "crm_stage",
        None,
        hope_crm::ops::create_stage(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_stage", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-056/057 分配规则启用/停用。
pub async fn transition_route_rule(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_route_rule", id, &act).await?;
    let action = format!("crm_route_rule.transition:{act}");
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
        "crm_route_rule",
        Some(id),
        hope_crm::ops::transition_route_rule(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_route_rule", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-058/059 分配成员停用/启用。
pub async fn transition_route_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_route_member", id, &act).await?;
    let action = format!("crm_route_member.transition:{act}");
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
        "crm_route_member",
        Some(id),
        hope_crm::ops::transition_route_member(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_route_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-065/066 销售流程启用/停用。
pub async fn transition_pipeline(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<CmsActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_pipeline", id, &act).await?;
    let action = format!("crm_pipeline.transition:{act}");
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
        "crm_pipeline",
        Some(id),
        hope_crm::ops::transition_pipeline(&mut tx, &wctx, id, &act, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_pipeline", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-017 预约产品演示。
pub async fn create_demo(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateDemo>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "crm_opportunity",
        body.opportunity_id,
        "update",
    )
    .await?;
    let action = "crm_demo.create";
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
        "crm_demo",
        Some(body.opportunity_id),
        hope_crm::ops::create_demo(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "demo_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_demo", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-024 预约演示改期。
pub async fn reschedule_demo(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<DemoRescheduleReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "crm_demo", id, "update").await?;
    let action = "crm_demo.reschedule";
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
        "crm_demo",
        Some(id),
        hope_crm::ops::reschedule_demo(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    let new_id = id_from(&data, "demo_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("crm_demo", new_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-02-070~074 产品演示确认/开始/完成/缺席/取消。
pub async fn transition_demo(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path((id, action_code)): Path<(Uuid, String)>,
    ApiJson(body): ApiJson<DemoActionReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let act = action_code.to_ascii_lowercase();
    authorize_existing(&state, &req_id, &principal, "crm_demo", id, &act).await?;
    let action = format!("crm_demo.transition:{act}");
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
        "crm_demo",
        Some(id),
        hope_crm::ops::transition_demo(&mut tx, &wctx, id, &act, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("crm_demo", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 客户中心企业成员（API-01-132/133/134）
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct PortalMembersQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

/// API-01-132 查询企业成员。
pub async fn portal_members(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    ApiQuery(q): ApiQuery<PortalMembersQuery>,
) -> Result<axum::response::Response, ApiErr> {
    authorize_portal_member(
        &state,
        &ctx.request_id,
        &principal,
        "member_list",
        "01_132_MEMBER_SCOPE",
    )
    .await?;
    let (items, page) =
        hope_crm::ops::portal_members(&state.pool, &principal, q.cursor.as_deref(), q.limit)
            .await
            .map_err(|e| api_err(&ctx.request_id, e))?;
    let envelope = ok_page(&ctx.request_id, json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}

/// API-01-133 编辑企业成员资料。
pub async fn patch_portal_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PortalMemberPatch>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_portal_member(
        &state,
        &req_id,
        &principal,
        "member_update",
        "01_133_MEMBER_SCOPE",
    )
    .await?;
    let action = format!("portal.member.update:{id}");
    let payload =
        json!({"member_id": id, "department": body.department, "job_title": body.job_title});
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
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
        "iam_member",
        Some(id),
        hope_crm::ops::patch_portal_member(
            &mut tx,
            &principal,
            &wctx,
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
        &action,
        &headers,
        ("iam_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-01-134 停用本企业成员（离职撤权）。
pub async fn disable_portal_member(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<ReasonOnly>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_portal_member(
        &state,
        &req_id,
        &principal,
        "member_disable",
        "01_134_MEMBER_SCOPE",
    )
    .await?;
    let action = format!("portal.member.disable:{id}");
    let payload = json!({"member_id": id, "reason": body.reason});
    let mut tx = match start_write(&state, &principal, &action, &headers, &payload)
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
        "iam_member",
        Some(id),
        hope_crm::ops::disable_portal_member(
            &mut tx,
            &principal,
            &wctx,
            id,
            if_match(&headers),
            &body.reason
        )
        .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        &action,
        &headers,
        ("iam_member", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}
