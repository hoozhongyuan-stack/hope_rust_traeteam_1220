use std::collections::HashMap;

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use hope_core::response::ok_page;
use hope_core::{ApiError, TargetObject};
use hope_db::audit::{self, AuditFilter};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiErr, ApiOk, ApiResult, map_err};
use crate::extract::{ApiQuery, Auth, RequestCtx};
use crate::handlers::authorize_target;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct RecordQuery {
    account_id: Option<Uuid>,
    object_type: Option<String>,
    object_id: Option<Uuid>,
    action: Option<String>,
    result: Option<String>,
    limit: Option<i64>,
}

fn map_resource(path: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match path {
        "org-dept" => ("org_dept", "list", "read"),
        "org-head" => ("org_head", "list", "read"),
        "org-position" => ("org_position", "list", "read"),
        // B1-FE-06：岗位默认角色配置列表（API-09-058），鉴权资源归 org_position
        "org-position-role" => ("org_position_role", "config_roles", "config_roles"),
        "org-assignment" => ("org_assignment", "list", "read"),
        "org-employee" => ("org_employee", "list", "read"),
        "org-handover" => ("org_handover", "list", "read"),
        "org-handover-item" => ("org_handover_item", "list", "read"),
        "iam-account" => ("iam_account", "list", "read"),
        "iam-member" => ("iam_member", "list", "read"),
        "iam-role" => ("iam_role", "list", "read"),
        "iam-binding" => ("iam_binding", "list", "read"),
        "iam-rule" => ("iam_rule", "list", "read"),
        "sys-entity" => ("sys_entity", "list", "read"),
        "sys-setting" => ("sys_setting", "list", "read"),
        "sys-calendar" => ("sys_calendar", "list", "read"),
        "sys-calendar-day" => ("sys_calendar_day", "list_day", "read_day"),
        "sys-dict-item" => ("sys_dict_item", "list", "read"),
        "sys-profile" => ("sys_profile", "list", "read"),
        "cms-site" => ("cms_site", "list", "read"),
        "cms-domain" => ("cms_domain", "list", "read"),
        "cms-page" => ("cms_page", "list", "read"),
        "cms-component" => ("cms_component", "list", "read"),
        "cms-template" => ("cms_template", "list", "read"),
        "cms-page-version" => ("cms_page_version", "list", "read"),
        "cms-directory" => ("cms_directory", "list", "read"),
        "cms-content" => ("cms_content", "list", "read"),
        "cms-model" => ("cms_model", "list", "read"),
        "cms-content-version" => ("cms_content_version", "list", "read"),
        "cms-content-link" => ("cms_content_link", "list", "read"),
        "cms-release" => ("cms_release", "list", "read"),
        "cms-release-item" => ("cms_release_item", "list", "read"),
        "cms-media" => ("cms_media", "list", "read"),
        "cms-media-ref" => ("cms_media_ref", "list", "read"),
        "cms-form" => ("cms_form", "list", "read"),
        "cms-campaign" => ("cms_campaign", "list", "read"),
        "cms-prompt" => ("cms_prompt", "list", "read"),
        "cms-submission" => ("cms_submission", "list", "read"),
        "cms-seo-rule" => ("cms_seo_rule", "list", "read"),
        "cms-seo-issue" => ("cms_seo_issue", "list", "read"),
        "cms-chat" => ("cms_chat", "list", "read"),
        "cms-chat-line" => ("cms_chat_line", "list", "read"),
        "cms-campaign-cost" => ("cms_campaign_cost", "list", "read"),
        "crm-lead" => ("crm_lead", "list", "read"),
        "crm-customer" => ("crm_customer", "list", "read"),
        "crm-contact" => ("crm_contact", "list", "read"),
        "crm-contact-method" => ("crm_contact_method", "list", "read"),
        "crm-customer-contact" => ("crm_customer_contact", "list", "read"),
        "crm-tag" => ("crm_tag", "list", "read"),
        "crm-customer-tag" => ("crm_customer_tag", "list", "read"),
        "crm-intent" => ("crm_intent", "list", "read"),
        "crm-inquiry" => ("crm_inquiry", "list", "read"),
        "crm-conversion" => ("crm_conversion", "list", "read"),
        "crm-pool" => ("crm_pool", "list", "read"),
        "crm-route-rule" => ("crm_route_rule", "list", "read"),
        "crm-route-member" => ("crm_route_member", "list", "read"),
        "crm-assignment" => ("crm_assignment", "list", "read"),
        "crm-protection" => ("crm_protection", "list", "read"),
        "crm-review" => ("crm_review", "list", "read"),
        "crm-collaborator" => ("crm_collaborator", "list", "read"),
        "crm-follow" => ("crm_follow", "list", "read"),
        "crm-follow-revision" => ("crm_follow_revision", "list", "read"),
        "crm-follow-plan" => ("crm_follow_plan", "list", "read"),
        "crm-pipeline" => ("crm_pipeline", "list", "read"),
        "crm-stage" => ("crm_stage", "list", "read"),
        "crm-opportunity" => ("crm_opportunity", "list", "read"),
        "crm-opp-contact" => ("crm_opp_contact", "list", "read"),
        "crm-opp-product" => ("crm_opp_product", "list", "read"),
        "crm-stage-event" => ("crm_stage_event", "list", "read"),
        "crm-demo" => ("crm_demo", "list", "read"),
        "crm-quote" => ("crm_quote", "list", "read"),
        "crm-quote-line" => ("crm_quote_line", "list", "read"),
        "crm-demo-participant" => ("crm_demo_participant", "list", "read"),
        "crm-quote-delivery" => ("crm_quote_delivery", "list", "read"),
        "desk-todo" => ("desk_todo", "list", "read"),
        "pr-product" => ("pr_product", "list", "read"),
        "pr-edition" => ("pr_edition", "list", "read"),
        // 模块 03 合同管理（B3 S1）：列表/详情走合同专用查询（筛选、游标分页与 03_0xx 错误码）
        "ct-template" => ("ct_template", "list", "read"),
        "ct-contract" => ("ct_contract", "list", "read"),
        "ct-version" => ("ct_version", "list", "read"),
        "ct-line" => ("ct_line", "list", "read"),
        "ct-quote-use" => ("ct_quote_use", "list", "read"),
        "ct-party-sign" => ("ct_party_sign", "list", "read"),
        "ct-event" => ("ct_event", "list", "read"),
        "ct-change" => ("ct_change", "list", "read"),
        "ct-member" => ("ct_member", "list", "read"),
        "ct-disclosure" => ("ct_disclosure", "list", "read"),
        "ct-delivery-job" => ("ct_delivery_job", "list", "read"),
        "ct-effect-basis" => ("ct_effect_basis", "list", "read"),
        // 模块 04 项目交付（B3 S2）：列表/详情走项目交付专用查询（筛选、游标分页与 04_0xx 错误码）
        "pm-project" => ("pm_project", "list", "read"),
        "pm-scope" => ("pm_scope", "list", "read"),
        "pm-member" => ("pm_member", "list", "read"),
        "pm-template" => ("pm_template", "list", "read"),
        "pm-milestone" => ("pm_milestone", "list", "read"),
        "pm-requirement" => ("pm_requirement", "list", "read"),
        "pm-task" => ("pm_task", "list", "read"),
        "pm-dependency" => ("pm_dependency", "list", "read"),
        "pm-worklog" => ("pm_worklog", "list", "read"),
        "pm-risk" => ("pm_risk", "list", "read"),
        "pm-change" => ("pm_change", "list", "read"),
        "pm-defect" => ("pm_defect", "list", "read"),
        "pm-deployment" => ("pm_deployment", "list", "read"),
        "pm-delivery" => ("pm_delivery", "list", "read"),
        "pm-acceptance" => ("pm_acceptance", "list", "read"),
        "pm-handover" => ("pm_handover", "list", "read"),
        "pm-event" => ("pm_event", "list", "read"),
        "pm-accept-item" => ("pm_accept_item", "list", "read"),
        // 模块 05 工单管理（B3 S3）：列表/详情走工单专用查询（筛选、游标分页与 05_0xx 错误码）
        "svc-group" => ("svc_group", "list", "read"),
        "svc-shift" => ("svc_shift", "list", "read"),
        "svc-category" => ("svc_category", "list", "read"),
        "svc-incident" => ("svc_incident", "list", "read"),
        "svc-ticket" => ("svc_ticket", "list", "read"),
        "svc-scope" => ("svc_scope", "list", "read"),
        "svc-link" => ("svc_link", "list", "read"),
        "svc-assignment" => ("svc_assignment", "list", "read"),
        "svc-message" => ("svc_message", "list", "read"),
        "svc-attachment" => ("svc_attachment", "list", "read"),
        "svc-transition" => ("svc_transition", "list", "read"),
        "svc-sla-rule" => ("svc_sla_rule", "list", "read"),
        "svc-clock" => ("svc_clock", "list", "read"),
        "svc-pause" => ("svc_pause", "list", "read"),
        "svc-worklog" => ("svc_worklog", "list", "read"),
        "svc-remote" => ("svc_remote", "list", "read"),
        "svc-charge" => ("svc_charge", "list", "read"),
        "svc-solution" => ("svc_solution", "list", "read"),
        "svc-rating" => ("svc_rating", "list", "read"),
        _ => return None,
    })
}

fn audit_scope_filter(principal: &hope_core::Principal) -> AuditFilter {
    AuditFilter {
        site_id: principal.site_id,
        entity_id: principal.entity_id,
        customer_id: principal.customer_id,
        self_account_id: Some(principal.account_id),
        wide: false,
        ..Default::default()
    }
}

/// B1-R14：具备全授权 sys_audit 读取规则的审计员/管理员可跨身份域（未知账号、客户事件）
/// 读取审计，但仍受站点闭合约束。
async fn audit_wide_allowed(
    state: &AppState,
    principal: &hope_core::Principal,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    let Ok(rules) =
        hope_iam::load_rules(&state.pool, principal.account_id, principal.member_id, now).await
    else {
        return false;
    };
    rules.iter().any(|r| {
        r.effect == hope_core::Effect::Allow
            && (r.resource == "sys_audit" || r.resource == "*")
            && matches!(r.action.as_str(), "list" | "read" | "*")
            && r.scope_kind == hope_core::ScopeKind::AllAuthorized
            && r.scope_spec.customer_ids.is_empty()
            && r.starts_at <= now
            && r.ends_at.is_none_or(|e| e > now)
    })
}

pub async fn list_records(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    Path(resource): Path<String>,
    ApiQuery(query): ApiQuery<RecordQuery>,
    RawQuery(raw_query): RawQuery,
) -> Result<axum::response::Response, ApiErr> {
    let req_id = ctx.request_id;
    let now = state.now();
    // 模块 11 企业知识库（B5 S2）：服务端筛选、游标分页与 11_0xx_FILTER/CURSOR 错误码
    if hope_ai::query::is_ai_resource(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let v =
            hope_ai::query::list_records(&state.pool, &req_id, &principal, &resource, &params, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        let items = v.get("items").cloned().unwrap_or(json!([]));
        let page_v = v.get("page").cloned().unwrap_or(json!({}));
        let page = hope_core::response::Page {
            has_more: page_v
                .get("has_more")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            next_cursor: page_v
                .get("next_cursor")
                .and_then(|x| x.as_str())
                .map(String::from),
            total: None,
        };
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    if let Some(internal) = hope_knowledge::query::internal_of(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let (items, has_more, next_cursor, total) = hope_knowledge::query::list_records(
            &state.pool,
            &req_id,
            &principal,
            internal,
            &params,
            now,
        )
        .await
        .map_err(|e| map_err(&req_id, e))?;
        let page = hope_core::response::Page {
            has_more,
            next_cursor,
            total,
        };
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    // 模块 10 审批中心（B5 S1）：服务端筛选、游标分页与 10_0xx_FILTER/CURSOR 错误码
    if let Some(internal) = hope_workflow::query::internal_of(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let (items, has_more, next_cursor) =
            hope_workflow::query::list_records(&state.pool, &principal, internal, &params, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        let page = hope_core::response::Page {
            has_more,
            next_cursor,
            total: None,
        };
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    // 模块 03 合同管理：服务端筛选、游标分页与 03_0xx_FILTER/CURSOR 错误码
    if let Some(internal) = hope_contract::query::internal_of(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let (items, page) =
            hope_contract::query::list_records(&state.pool, &principal, internal, &params, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    // 模块 04 项目交付：服务端筛选、游标分页与 04_0xx_FILTER/CURSOR 错误码
    if let Some(internal) = hope_delivery::query::internal_of(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let (items, page) =
            hope_delivery::query::list_records(&state.pool, &principal, internal, &params, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    // 模块 05 工单管理：服务端筛选、游标分页与 05_0xx_FILTER/CURSOR 错误码
    if let Some(internal) = hope_ticket::query::internal_of(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let (items, page) =
            hope_ticket::query::list_records(&state.pool, &principal, internal, &params, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    // 模块 06 财务（B4 S1）：服务端筛选、游标分页与 06_0xx_FILTER/CURSOR 错误码
    if let Some(internal) = hope_finance::query::internal_of(&resource) {
        let params: HashMap<String, String> =
            serde_urlencoded::from_str(raw_query.as_deref().unwrap_or("")).unwrap_or_default();
        let (items, page) =
            hope_finance::query::list_records(&state.pool, &principal, internal, &params, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        let envelope = ok_page(&req_id, json!({"items": items}), page);
        return Ok(axum::Json(envelope).into_response());
    }
    if resource == "sys-audit" {
        let target = TargetObject {
            resource: "sys_audit",
            id: Uuid::nil(),
            site_id: principal.site_id,
            entity_id: principal.entity_id,
            customer_id: principal.customer_id,
            ..Default::default()
        };
        authorize_target(&state, &req_id, &principal, &target, "sys_audit", "list").await?;
        let mut filter = audit_scope_filter(&principal);
        filter.wide = audit_wide_allowed(&state, &principal, now).await;
        filter.account_id = query.account_id;
        filter.object_type = query.object_type;
        filter.object_id = query.object_id;
        filter.action = query.action;
        filter.result = query.result;
        filter.limit = query.limit.unwrap_or(20);
        let items = audit::list(&state.pool, &filter)
            .await
            .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, json!({"items": items})).into_response());
    }
    let Some((internal, list_action, _)) = map_resource(&resource) else {
        return Err(map_err(&req_id, ApiError::not_found()));
    };
    let items = hope_iam::list_records(&state.pool, &principal, internal, list_action, now)
        .await
        .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"items": items})).into_response())
}

pub async fn get_ai_agent(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    Path(id): Path<Uuid>,
) -> ApiResult {
    get_record_impl(&state, ctx, &principal, "ai-agent", id).await
}

pub async fn get_record(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    Path((resource, id)): Path<(String, Uuid)>,
) -> ApiResult {
    get_record_impl(&state, ctx, &principal, &resource, id).await
}

async fn get_record_impl(
    state: &AppState,
    ctx: RequestCtx,
    principal: &hope_core::Principal,
    resource: &str,
    id: Uuid,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
    if hope_ai::query::is_ai_resource(resource) {
        let data = hope_ai::query::get_record(&state.pool, &req_id, principal, resource, id, now)
            .await
            .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if let Some(internal) = hope_knowledge::query::internal_of(resource) {
        let data =
            hope_knowledge::query::get_record(&state.pool, &req_id, principal, internal, id, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if let Some(internal) = hope_workflow::query::internal_of(resource) {
        let data = hope_workflow::query::get_record(&state.pool, principal, internal, id, now)
            .await
            .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if let Some(internal) = hope_contract::query::internal_of(resource) {
        let data =
            hope_contract::query::get_record(&state.pool, &req_id, principal, internal, id, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if let Some(internal) = hope_delivery::query::internal_of(resource) {
        let data =
            hope_delivery::query::get_record(&state.pool, &req_id, principal, internal, id, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if let Some(internal) = hope_ticket::query::internal_of(resource) {
        let data =
            hope_ticket::query::get_record(&state.pool, &req_id, principal, internal, id, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if let Some(internal) = hope_finance::query::internal_of(resource) {
        let data =
            hope_finance::query::get_record(&state.pool, &req_id, principal, internal, id, now)
                .await
                .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, data));
    }
    if resource == "sys-audit" {
        // 审计详情与列表一致：先用会话自身范围做通用读权限校验，
        // 再由 audit::get 的范围谓词过滤；越界对象返回 404，不泄露存在性（B1-QA-04）。
        let target = TargetObject {
            resource: "sys_audit",
            id: Uuid::nil(),
            site_id: principal.site_id,
            entity_id: principal.entity_id,
            customer_id: principal.customer_id,
            ..Default::default()
        };
        authorize_target(state, &req_id, principal, &target, "sys_audit", "read").await?;
        let mut filter = audit_scope_filter(principal);
        filter.wide = audit_wide_allowed(state, principal, now).await;
        let item = audit::get(&state.pool, id, &filter)
            .await
            .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(
            &req_id,
            serde_json::to_value(item).unwrap_or_default(),
        ));
    }
    let Some((internal, _, read_action)) = map_resource(resource) else {
        return Err(map_err(&req_id, ApiError::not_found()));
    };
    let data = hope_iam::get_record(
        &state.pool,
        &req_id,
        principal,
        internal,
        read_action,
        id,
        now,
    )
    .await
    .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, data))
}

macro_rules! record_get_wrapper {
    ($name:ident, $resource:literal) => {
        pub async fn $name(
            State(state): State<AppState>,
            ctx: RequestCtx,
            _headers: HeaderMap,
            Auth(principal): Auth,
            Path(id): Path<Uuid>,
        ) -> ApiResult {
            get_record_impl(&state, ctx, &principal, $resource, id).await
        }
    };
}

record_get_wrapper!(get_org_dept, "org-dept");
record_get_wrapper!(get_org_employee, "org-employee");
record_get_wrapper!(get_org_position, "org-position");
record_get_wrapper!(get_iam_role, "iam-role");
record_get_wrapper!(get_sys_dict_item, "sys-dict-item");
record_get_wrapper!(get_cms_site, "cms-site");
record_get_wrapper!(get_cms_page, "cms-page");
record_get_wrapper!(get_cms_domain, "cms-domain");
record_get_wrapper!(get_cms_directory, "cms-directory");
record_get_wrapper!(get_crm_lead, "crm-lead");
record_get_wrapper!(get_crm_customer, "crm-customer");
record_get_wrapper!(get_crm_opportunity, "crm-opportunity");
record_get_wrapper!(get_crm_contact, "crm-contact");
record_get_wrapper!(get_ct_contract, "ct-contract");
record_get_wrapper!(get_pm_project, "pm-project");
record_get_wrapper!(get_pm_task, "pm-task");

record_get_wrapper!(get_svc_group, "svc-group");
