//! 模块 03 合同管理（B3 S1）：API-03-001 ~ API-03-034 与门户只读接口。
//! 全部写操作：Idempotency-Key 首响应快照、If-Match 版本、逐对象鉴权、同事务审计脱敏。

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_contract::models::{
    ActionReq, ChangeReq, CheckReq, CreateContract, CreateTemplate, CreateVersion, DisclosureReq,
    EvidenceReq, PatchContract, SignReq,
};
use hope_core::response::ok_page;
use hope_core::{ApiError, Page, Principal, Realm, TargetObject};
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

fn contract_create_target(principal: &Principal, body: &CreateContract) -> TargetObject {
    TargetObject {
        resource: "ct_contract",
        id: Uuid::nil(),
        owner_employee_id: principal.employee_id,
        dept_id: principal.primary_dept_id,
        entity_id: Some(body.entity_id),
        customer_id: Some(body.customer_id),
        site_id: principal.site_id,
        ..Default::default()
    }
}

fn template_create_target(principal: &Principal, body: &CreateTemplate) -> TargetObject {
    TargetObject {
        resource: "ct_template",
        id: Uuid::nil(),
        entity_id: Some(body.entity_id),
        site_id: principal.site_id,
        ..Default::default()
    }
}

fn portal_target(principal: &Principal, id: Uuid) -> TargetObject {
    TargetObject {
        resource: "ct_contract",
        id,
        customer_id: principal.customer_id,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// 业务操作（API-03-001 ~ 007、011）
// ---------------------------------------------------------------------------

/// API-03-001 登记合同模板。
pub async fn create_template(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateTemplate>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = template_create_target(&principal, &body);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "ct_template",
        "create",
    )
    .await?;
    let action = "ct_template.create";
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
        "ct_template",
        None,
        hope_contract::service::create_template(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "template_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_template", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-002 起草合同。
pub async fn create_contract(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    ApiJson(body): ApiJson<CreateContract>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let target = contract_create_target(&principal, &body);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "ct_contract",
        "create",
    )
    .await?;
    let action = "ct_contract.create";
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
        "ct_contract",
        None,
        hope_contract::service::create_contract(&mut tx, &wctx, &body).await
    );
    let id = id_from(&data, "contract_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_contract", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-003 编制合同版本。
pub async fn create_version(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(contract_id): Path<Uuid>,
    ApiJson(body): ApiJson<CreateVersion>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "ct_contract",
        contract_id,
        "version",
    )
    .await?;
    let action = "ct_contract.version";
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
        "ct_contract",
        Some(contract_id),
        hope_contract::service::create_version(
            &mut tx,
            &wctx,
            contract_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let vid = id_from(&data, "version_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_version", vid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-004 登记签署凭证。
pub async fn register_signature(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(version_id): Path<Uuid>,
    ApiJson(body): ApiJson<SignReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "ct_version",
        version_id,
        "sign",
    )
    .await?;
    let action = "ct_version.sign";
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
        "ct_version",
        Some(version_id),
        hope_contract::service::register_signature(
            &mut tx,
            &wctx,
            version_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let sid = id_from(&data, "signature_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_party_sign", sid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-005 核验生效依据。
pub async fn verify_evidence(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(version_id): Path<Uuid>,
    ApiJson(body): ApiJson<EvidenceReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "ct_version",
        version_id,
        "evidence",
    )
    .await?;
    let action = "ct_version.evidence";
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
        "ct_version",
        Some(version_id),
        hope_contract::service::verify_evidence(
            &mut tx,
            &wctx,
            version_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let bid = id_from(&data, "basis_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_effect_basis", bid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-006 提交补充协议。
pub async fn create_change(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(version_id): Path<Uuid>,
    ApiJson(body): ApiJson<ChangeReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "ct_version",
        version_id,
        "change",
    )
    .await?;
    let action = "ct_version.change";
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
        "ct_version",
        Some(version_id),
        hope_contract::service::create_change(
            &mut tx,
            &wctx,
            version_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let cid = id_from(&data, "change_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_change", cid),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-007 开放合同资料。
pub async fn create_disclosure(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(version_id): Path<Uuid>,
    ApiJson(body): ApiJson<DisclosureReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "ct_version",
        version_id,
        "disclose",
    )
    .await?;
    let action = "ct_version.disclose";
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
        "ct_version",
        Some(version_id),
        hope_contract::service::create_disclosure(
            &mut tx,
            &wctx,
            version_id,
            if_match(&headers),
            &body
        )
        .await
    );
    let did = id_from(&data, "disclosure_id");
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_disclosure", did),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-011 签署拒签与复核。
pub async fn check_signature(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(sign_id): Path<Uuid>,
    ApiJson(body): ApiJson<CheckReq>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(
        &state,
        &req_id,
        &principal,
        "ct_party_sign",
        sign_id,
        "check",
    )
    .await?;
    let action = "ct_party_sign.check";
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
        "ct_party_sign",
        Some(sign_id),
        hope_contract::service::check_signature(&mut tx, &wctx, sign_id, if_match(&headers), &body)
            .await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_party_sign", sign_id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-012 修改合同主档基础资料。
pub async fn patch_contract(
    State(state): State<AppState>,
    ctx: RequestCtx,
    headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
    ApiJson(body): ApiJson<PatchContract>,
) -> ApiResult {
    let req_id = ctx.request_id;
    authorize_existing(&state, &req_id, &principal, "ct_contract", id, "update").await?;
    let action = "ct_contract.update";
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
        "ct_contract",
        Some(id),
        hope_contract::service::patch_contract(&mut tx, &wctx, id, if_match(&headers), &body).await
    );
    finish_write_snapshot(
        &state,
        tx,
        &principal,
        action,
        &headers,
        ("ct_contract", id),
        Some(&data),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

// ---------------------------------------------------------------------------
// 人工流转（API-03-013 ~ 034）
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
    transition_template,
    "ct_template",
    "ct_template",
    hope_contract::service::transition_template
);
transition_handler!(
    transition_contract,
    "ct_contract",
    "ct_contract",
    hope_contract::service::transition_contract
);
transition_handler!(
    transition_version,
    "ct_version",
    "ct_version",
    hope_contract::service::transition_version
);
transition_handler!(
    transition_change,
    "ct_change",
    "ct_change",
    hope_contract::service::transition_change
);
transition_handler!(
    transition_job,
    "ct_delivery_job",
    "ct_delivery_job",
    hope_contract::service::transition_job
);

// ---------------------------------------------------------------------------
// 客户中心只读合同接口（API-03-008 ~ 010，UI-03-07）
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct PortalContractQuery {
    keyword: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct PortalDocQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

fn require_customer_realm(principal: &Principal, req_id: &str) -> ApiResult<()> {
    if principal.realm != Realm::Customer || principal.customer_id.is_none() {
        return Err(api_err(
            req_id,
            ApiError::new(403, "03_008_PORTAL_CONTRACT", "仅客户成员可访问"),
        ));
    }
    Ok(())
}

/// API-03-008 列出获授权合同。
pub async fn portal_list(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    ApiQuery(q): ApiQuery<PortalContractQuery>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, Uuid::nil());
    authorize_target(&state, &req_id, &principal, &target, "ct_contract", "list").await?;
    let (items, page) = hope_contract::portal::portal_list(
        &state.pool,
        &principal,
        q.keyword.as_deref(),
        q.cursor.as_deref(),
        q.limit,
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let envelope = ok_page(&req_id, json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}

/// API-03-009 查阅客户合同。
pub async fn portal_view(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(contract_id): Path<Uuid>,
) -> ApiResult {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, contract_id);
    authorize_target(&state, &req_id, &principal, &target, "ct_contract", "read").await?;
    let data =
        hope_contract::portal::portal_view(&state.pool, &principal, contract_id, state.now())
            .await
            .map_err(|e| api_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

/// API-03-010 查询客户签署凭据。
pub async fn portal_documents(
    State(state): State<AppState>,
    ctx: RequestCtx,
    Auth(principal): Auth,
    Path(contract_id): Path<Uuid>,
    ApiQuery(q): ApiQuery<PortalDocQuery>,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    require_customer_realm(&principal, &req_id)?;
    let target = portal_target(&principal, contract_id);
    authorize_target(
        &state,
        &req_id,
        &principal,
        &target,
        "ct_contract",
        "documents",
    )
    .await?;
    let (items, page) = hope_contract::portal::portal_documents(
        &state.pool,
        &principal,
        contract_id,
        q.cursor.as_deref(),
        q.limit,
        state.now(),
    )
    .await
    .map_err(|e| api_err(&req_id, e))?;
    let envelope = ok_page(&req_id, json!({"items": items}), page);
    Ok(axum::Json(envelope).into_response())
}

/// 供通用记录路由调用的合同列表查询参数（白名单在 query.rs 内校验）。
pub async fn ct_list(
    state: &AppState,
    principal: &Principal,
    resource: &str,
    query: HashMap<String, String>,
) -> Result<(Vec<Value>, Page), ApiError> {
    hope_contract::query::list_records(&state.pool, principal, resource, &query, state.now()).await
}
