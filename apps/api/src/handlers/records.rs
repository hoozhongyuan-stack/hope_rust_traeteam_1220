use axum::extract::{Path, State};
use axum::http::HeaderMap;
use hope_core::{ApiError, TargetObject};
use hope_db::audit::{self, AuditFilter};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::error::{ApiOk, ApiResult, map_err};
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
        _ => return None,
    })
}

fn audit_scope_filter(principal: &hope_core::Principal) -> AuditFilter {
    AuditFilter {
        site_id: principal.site_id,
        entity_id: principal.entity_id,
        customer_id: principal.customer_id,
        self_account_id: Some(principal.account_id),
        ..Default::default()
    }
}

pub async fn list_records(
    State(state): State<AppState>,
    ctx: RequestCtx,
    _headers: HeaderMap,
    Auth(principal): Auth,
    Path(resource): Path<String>,
    ApiQuery(query): ApiQuery<RecordQuery>,
) -> ApiResult {
    let req_id = ctx.request_id;
    let now = state.now();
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
        filter.account_id = query.account_id;
        filter.object_type = query.object_type;
        filter.object_id = query.object_id;
        filter.action = query.action;
        filter.result = query.result;
        filter.limit = query.limit.unwrap_or(20);
        let items = audit::list(&state.pool, &filter)
            .await
            .map_err(|e| map_err(&req_id, e))?;
        return Ok(ApiOk::new(&req_id, json!({"items": items})));
    }
    let Some((internal, list_action, _)) = map_resource(&resource) else {
        return Err(map_err(&req_id, ApiError::not_found()));
    };
    let items = hope_iam::list_records(&state.pool, &principal, internal, list_action, now)
        .await
        .map_err(|e| map_err(&req_id, e))?;
    Ok(ApiOk::new(&req_id, json!({"items": items})))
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
        let filter = audit_scope_filter(principal);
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
