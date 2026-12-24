use axum::Router;
use axum::middleware;
use axum::routing::{get, patch, post, put};

use crate::handlers::{auth, iam, records, settings, sites};
use crate::middleware::request_context;
use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        // 健康检查
        .route("/api/v1/ops/health", get(settings::health))
        .route("/api/v1/ops/readiness", get(settings::readiness))
        // 认证
        .route("/api/v1/auth/sessions", post(auth::login))
        .route("/api/v1/auth/sessions/verify", post(auth::verify_mfa))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/csrf", get(auth::csrf))
        .route(
            "/api/v1/auth/password/complete",
            post(auth::complete_password),
        )
        // 模块 09：组织、员工、角色、规则、交接、账号
        .route("/api/v1/staff/departments", post(iam::create_dept))
        .route(
            "/api/v1/staff/records/org-dept/{id}",
            get(records::get_org_dept).patch(iam::update_dept),
        )
        .route(
            "/api/v1/staff/records/org-position/{id}",
            get(records::get_org_position),
        )
        .route(
            "/api/v1/staff/departments/{id}/parent",
            patch(iam::reparent_dept),
        )
        .route("/api/v1/staff/departments/{id}/heads", post(iam::set_head))
        .route("/api/v1/staff/positions", post(iam::create_position))
        .route(
            "/api/v1/staff/positions/{id}/roles",
            put(iam::position_roles),
        )
        .route("/api/v1/staff/employees", post(iam::create_employee))
        .route(
            "/api/v1/staff/records/org-employee/{id}",
            get(records::get_org_employee).patch(iam::update_employee),
        )
        .route(
            "/api/v1/staff/employees/{id}/assignments",
            post(iam::create_assignment),
        )
        .route(
            "/api/v1/staff/employees/{id}/account",
            post(iam::create_account),
        )
        .route(
            "/api/v1/staff/accounts/{id}/reset",
            post(iam::reset_account),
        )
        .route(
            "/api/v1/staff/accounts/{id}/disable",
            post(iam::disable_account),
        )
        .route(
            "/api/v1/staff/accounts/{id}/bindings",
            post(iam::create_binding),
        )
        .route("/api/v1/staff/roles", post(iam::create_role))
        .route(
            "/api/v1/staff/records/iam-role/{id}",
            get(records::get_iam_role).patch(iam::update_role),
        )
        .route("/api/v1/staff/access-rules", post(iam::create_rule))
        .route("/api/v1/staff/access-checks", post(iam::access_check))
        .route("/api/v1/staff/handovers", post(iam::create_handover))
        .route(
            "/api/v1/staff/sessions/{id}/revoke",
            post(iam::revoke_session),
        )
        .route("/api/v1/staff/sessions", get(iam::list_sessions))
        .route("/api/v1/portal/contexts", get(iam::contexts))
        .route("/api/v1/portal/context", post(iam::switch_context))
        .route("/api/v1/portal/me/profile", patch(iam::me_profile))
        .route(
            "/api/v1/staff/actions/org-dept/{id}/{action}",
            post(iam::transition_dept),
        )
        .route(
            "/api/v1/staff/actions/org-position/{id}/{action}",
            post(iam::transition_position),
        )
        .route(
            "/api/v1/staff/actions/org-employee/{id}/{action}",
            post(iam::transition_employee),
        )
        .route(
            "/api/v1/staff/actions/org-handover/{id}/{action}",
            post(iam::transition_handover),
        )
        .route(
            "/api/v1/staff/actions/org-handover-item/{id}/{action}",
            post(iam::transition_handover_item),
        )
        .route(
            "/api/v1/staff/actions/iam-role/{id}/{action}",
            post(iam::transition_role),
        )
        .route(
            "/api/v1/staff/actions/iam-account/{id}/{action}",
            post(iam::transition_account),
        )
        // 模块 15：主体、参数、字典、日历、初始化档案
        .route("/api/v1/staff/entities", post(settings::create_entity))
        .route(
            "/api/v1/staff/actions/sys-entity/{id}/{action}",
            post(settings::transition_entity),
        )
        .route(
            "/api/v1/ops/settings/preview",
            post(settings::preview_setting),
        )
        .route("/api/v1/ops/settings", post(settings::submit_setting))
        .route(
            "/api/v1/ops/actions/sys-setting/{id}/{action}",
            post(settings::transition_setting),
        )
        .route(
            "/api/v1/staff/definitions/sys-dict-item",
            post(settings::create_dict_item),
        )
        .route(
            "/api/v1/staff/records/sys-dict-item/{id}",
            get(records::get_sys_dict_item).patch(settings::update_dict_item),
        )
        .route(
            "/api/v1/staff/actions/sys-dict-item/{id}/{action}",
            post(settings::transition_dict_item),
        )
        .route("/api/v1/staff/calendars", post(settings::create_calendar))
        .route(
            "/api/v1/staff/calendars/{id}/exception",
            put(settings::calendar_exception),
        )
        .route(
            "/api/v1/staff/company-profile",
            put(settings::company_profile),
        )
        // 站点登记与配置
        .route("/api/v1/staff/sites", post(sites::create_site))
        .route(
            "/api/v1/staff/records/cms-site/{id}",
            get(records::get_cms_site).patch(sites::update_site),
        )
        .route("/api/v1/staff/sites/{id}/branding", patch(sites::branding))
        .route(
            "/api/v1/staff/actions/cms-site/{id}/{action}",
            post(sites::transition_site),
        )
        // 通用记录列表与详情（逐对象鉴权）
        .route(
            "/api/v1/staff/records/{resource}",
            get(records::list_records),
        )
        .route(
            "/api/v1/staff/records/{resource}/{id}",
            get(records::get_record),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            request_context,
        ))
        .with_state(state)
}
